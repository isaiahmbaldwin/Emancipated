use eframe::egui::*;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};

// Older versions of Windows can ignore the optional caption colors.
pub fn caption(handle: isize, c: Palette) {
    use windows_sys::Win32::UI::Controls::{
        SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
    };
    // Keep the native drag surface and caption buttons. Preserve the app and taskbar icons.
    let opts = WTA_OPTIONS {
        dwFlags: WTNCA_NODRAWICON | WTNCA_NODRAWCAPTION,
        dwMask: WTNCA_NODRAWICON | WTNCA_NODRAWCAPTION,
    };
    unsafe {
        SetWindowThemeAttribute(
            handle as _,
            WTA_NONCLIENT,
            (&raw const opts).cast(),
            std::mem::size_of_val(&opts) as u32,
        );
    }
    for (attr, color) in [
        (DWMWA_CAPTION_COLOR, c.page.lerp_to_gamma(c.card, 0.88)),
        (DWMWA_TEXT_COLOR, c.dim),
        (DWMWA_BORDER_COLOR, c.edge),
    ] {
        let value = u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
        unsafe {
            DwmSetWindowAttribute(handle as _, attr as u32, (&raw const value).cast(), 4);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub page: Color32,
    pub card: Color32,
    pub soft: Color32,
    pub fill: Color32,
    pub ink: Color32,
    pub dim: Color32,
    pub grid: Color32,
    pub edge: Color32,
    pub accent: Color32,
    pub pick: Color32,
    pub iris: Color32,
    pub iris_pick: Color32,
    pub down: Color32,
    pub warn: Color32,
}
const fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
// ArtCraft-style near-black surfaces with a single vivid accent: orange for
// normal use, purple (iris) swapped in for incognito by App::pal.
pub fn palette(light: bool) -> Palette {
    if light {
        Palette {
            page: rgb(0xf6f6f3),
            card: Color32::WHITE,
            soft: rgb(0xeeeeea),
            fill: rgb(0xe1e1dc),
            ink: rgb(0x141414),
            dim: rgb(0x5c5c63),
            grid: rgb(0xe4e4df),
            edge: rgb(0xc9c9c3),
            accent: rgb(0xb94b05),
            pick: rgb(0xff8a3a),
            iris: rgb(0x7c3aed),
            iris_pick: rgb(0xb794f6),
            down: rgb(0xbf2018),
            warn: rgb(0x9a6a00),
        }
    } else {
        Palette {
            page: rgb(0x0c0c0f),
            card: rgb(0x151519),
            soft: rgb(0x1d1d23),
            fill: rgb(0x2a2a31),
            ink: rgb(0xf3f2ef),
            dim: rgb(0x9a9aa2),
            grid: rgb(0x232329),
            edge: rgb(0x3a3a43),
            accent: rgb(0xff7a1a),
            pick: rgb(0xff7a1a),
            iris: rgb(0xb07cff),
            iris_pick: rgb(0xb07cff),
            down: rgb(0xff6b60),
            warn: rgb(0xffc24d),
        }
    }
}
pub fn text(t: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(t).size(size).color(color)
}
// Windows UI text falls back to bundled Inter when Segoe is unavailable.
pub fn ui_font(size: f32) -> FontId {
    FontId::new(size.max(13.), FontFamily::Name("controls".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}

pub fn setup(ctx: &Context) {
    let mut f = FontDefinitions::default();
    let normal = FontFamily::Proportional;
    let terminal = FontFamily::Monospace;
    for (family, name, file) in [
        (&normal, "symbol", "seguisym"),
        (&terminal, "terminal", "CascadiaMono"),
    ] {
        if let Ok(bytes) = std::fs::read(format!("C:/Windows/Fonts/{file}.ttf")) {
            f.font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            f.families.get_mut(family).unwrap().insert(0, name.into());
        }
    }
    f.font_data.insert(
        "Inter".into(),
        FontData::from_static(include_bytes!("../fonts/inter.ttf")).into(),
    );
    f.font_data.insert(
        "Archivo".into(),
        FontData::from_static(include_bytes!("../fonts/archivo.ttf")).into(),
    );
    f.families
        .get_mut(&normal)
        .unwrap()
        .insert(0, "Inter".into());
    let mut controls = f.families[&normal].clone();
    for (names, file) in [
        (f.families.get_mut(&normal).unwrap(), "segoeui"),
        (&mut controls, "seguisb"),
    ] {
        if let Ok(bytes) = std::fs::read(format!("C:/Windows/Fonts/{file}.ttf")) {
            f.font_data
                .insert(file.into(), FontData::from_owned(bytes).into());
            names.insert(0, file.into());
        }
    }
    f.families
        .insert(FontFamily::Name("controls".into()), controls);
    let mut heading = f.families[&normal].clone();
    heading.insert(0, "Archivo".into());
    f.families.insert(FontFamily::Name("title".into()), heading);
    f.font_data.insert(
        "Lucide".into(),
        FontData::from_static(include_bytes!("../fonts/lucide.ttf")).into(),
    );
    f.families
        .insert(FontFamily::Name("icons".into()), vec!["Lucide".into()]);
    ctx.set_fonts(f);
}
pub fn apply_theme(ctx: &Context, light: bool, accent: Color32) {
    let mut c = palette(light);
    c.accent = accent;
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(if light {
        SystemTheme::Light
    } else {
        SystemTheme::Dark
    }));
    let mut s = Style {
        visuals: if light {
            Visuals::light()
        } else {
            Visuals::dark()
        },
        ..Default::default()
    };
    let v = &mut s.visuals;
    v.window_corner_radius = CornerRadius::same(16);
    v.menu_corner_radius = CornerRadius::same(14);
    v.panel_fill = c.page;
    v.window_fill = c.card;
    v.extreme_bg_color = c.page;
    v.override_text_color = Some(c.ink);
    v.selection.bg_fill = c.accent.gamma_multiply(0.27);
    v.selection.stroke = Stroke::new(1.0_f32, c.accent);
    v.window_stroke = Stroke::new(1.0_f32, c.edge);
    let w = &mut v.widgets;
    for b in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.active,
        &mut w.hovered,
        &mut w.open,
    ] {
        b.corner_radius = CornerRadius::same(16);
        b.expansion = 0.;
        b.weak_bg_fill = c.card;
        b.bg_fill = c.fill;
        b.bg_stroke = Stroke::new(1.0_f32, c.edge);
        b.fg_stroke = Stroke::new(1.0_f32, c.ink);
    }
    for b in [&mut w.hovered, &mut w.active, &mut w.open] {
        b.bg_stroke = Stroke::new(1.0_f32, c.accent);
        b.weak_bg_fill = c.soft.lerp_to_gamma(c.accent, 0.08);
    }
    w.active.weak_bg_fill = c.soft.lerp_to_gamma(c.accent, 0.16);
    v.hyperlink_color = c.accent;
    s.spacing.button_padding = vec2(13., 8.);
    s.spacing.item_spacing = vec2(8., 8.);
    s.text_styles
        .insert(TextStyle::Body, FontId::proportional(15.));
    s.text_styles.insert(TextStyle::Button, ui_font(14.));
    s.text_styles.insert(TextStyle::Monospace, mono(14.));
    ctx.set_style(s);
}
pub fn glow(p: &Painter, c: Pos2, r: f32, color: Color32) {
    for i in (1..=16).rev() {
        let radius = r * i as f32 / 16.;
        p.circle_filled(
            c,
            radius,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (18 - i) / 3),
        );
    }
}
pub fn logo(p: &Painter, c: Pos2, size: f32, color: Color32) {
    for (l, t, r, b) in crate::mark::MARK {
        let k = size / 10.;
        let point = |x: i32, y: i32| c + vec2((x - 5) as f32 * k, (y - 5) as f32 * k);
        p.rect_filled(Rect::from_min_max(point(l, t), point(r, b)), 0, color);
    }
}
pub fn outline(p: &Painter, r: Rect, color: Color32) {
    p.rect_stroke(r, 15, Stroke::new(1.0_f32, color), StrokeKind::Inside);
}
pub fn control(ui: &Ui, id: &str, r: Rect, label: &str, c: Palette) -> Response {
    let a = mouse(ui, id, r);
    let p = ui.painter();
    let hover = a.hovered();
    if hover {
        p.rect_filled(r, 15, c.soft);
    }
    outline(p, r, if hover { c.accent } else { c.edge });
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        ui_font(14.),
        if hover { c.accent } else { c.ink },
    );
    a
}
// A full-width choice with a title and an explanation.
pub fn option(ui: &mut Ui, on: bool, name: &str, detail: &str, c: Palette) -> bool {
    let out = Frame::new()
        .inner_margin(Margin::symmetric(14, 11))
        .corner_radius(13)
        .fill(if on { c.soft } else { c.card })
        .stroke(Stroke::new(
            1.0_f32,
            if on {
                c.accent
            } else {
                c.edge.gamma_multiply(0.65)
            },
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.;
            let color = if on { c.accent } else { c.ink };
            ui.add(
                Label::new(RichText::new(name).font(ui_font(15.)).color(color)).selectable(false),
            );
            ui.add(Label::new(text(detail, 14., c.dim)).selectable(false));
        });
    let hit = out
        .response
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    hit.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
    if hit.hovered() || hit.has_focus() {
        ui.painter().rect_stroke(
            hit.rect,
            13,
            Stroke::new(1.0_f32, c.accent),
            StrokeKind::Inside,
        );
    }
    hit.clicked()
}
/// A box to type in, with a quiet hint and room around the text.
pub fn field<'a>(value: &'a mut String, hint: &str, rows: usize, c: Palette) -> TextEdit<'a> {
    let edit = match rows {
        1 => TextEdit::singleline(value),
        _ => TextEdit::multiline(value).desired_rows(rows),
    };
    edit.desired_width(f32::INFINITY)
        .font(FontId::proportional(14.5))
        .margin(Margin::symmetric(12, 9))
        .hint_text(text(hint, 13.5, c.dim))
}
pub fn box_ui(ui: &mut Ui, id: &str, rect: Rect) -> Ui {
    ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    )
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}
pub fn mouse(ui: &Ui, id: impl std::hash::Hash, r: Rect) -> Response {
    ui.interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}
pub fn message(ui: &mut Ui, s: &str, c: Palette) {
    use eframe::egui::text::LayoutJob;
    let mut code = false;
    for part in s.split("```") {
        if code {
            let snippet = part.trim_matches('\n');
            Frame::new()
                .inner_margin(14)
                .fill(c.page)
                .corner_radius(0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        Label::new(RichText::new(snippet).monospace().color(c.accent))
                            .wrap()
                            .selectable(true),
                    );
                });
        } else {
            for line in part.trim().lines() {
                if line.trim().is_empty() {
                    ui.add_space(4.);
                    continue;
                }
                let mut job = LayoutJob::default();
                let heading = line.starts_with('#');
                let line = if heading {
                    line.trim_start_matches('#').trim()
                } else {
                    line
                };
                for (b, span) in line.split("**").enumerate() {
                    for (i, frag) in span.split('`').enumerate() {
                        let mono = i % 2 == 1;
                        let font_id = if mono {
                            FontId::monospace(15.)
                        } else if heading {
                            title(18.)
                        } else if b % 2 == 1 {
                            ui_font(15.)
                        } else {
                            FontId::proportional(15.5)
                        };
                        job.append(
                            frag,
                            0.,
                            TextFormat {
                                font_id,
                                color: if mono { c.accent } else { c.ink },
                                ..Default::default()
                            },
                        );
                    }
                }
                ui.add(Label::new(job).wrap().selectable(true));
            }
        }
        code = !code;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The style kit must keep showing the app's real colors.
    #[test]
    fn style_kit_matches() {
        let css = include_str!("../style-kit/tokens.css").replace("\r\n", "\n");
        let page = include_str!("../style-kit/index.html").replace("\r\n", "\n");
        assert!(page.contains(&css), "index.html holds a copy of tokens.css");
        let json = include_str!("../style-kit/tokens.json");
        let json: serde_json::Value = serde_json::from_str(json).unwrap();
        for (theme, light) in [("dark", false), ("light", true)] {
            let c = palette(light);
            let start = css.find(&format!("[data-theme=\"{theme}\"] {{")).unwrap();
            let block = &css[start..start + css[start..].find('}').unwrap()];
            for (name, color) in [
                ("page", c.page),
                ("card", c.card),
                ("soft", c.soft),
                ("fill", c.fill),
                ("ink", c.ink),
                ("dim", c.dim),
                ("grid", c.grid),
                ("edge", c.edge),
                ("accent", c.accent),
                ("pick", c.pick),
                ("iris", c.iris),
                ("iris_pick", c.iris_pick),
                ("down", c.down),
                ("warn", c.warn),
            ] {
                let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
                assert_eq!(json["color"][theme][name], hex, "{theme} {name}");
                let line = format!("--{}: {hex};", name.replace('_', "-"));
                assert!(block.contains(&line), "{theme} {line}");
            }
        }
    }
}
