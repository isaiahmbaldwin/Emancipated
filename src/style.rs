use eframe::egui::*;
pub const BG: Color32 = Color32::from_rgb(22, 26, 29);
pub const SIDE: Color32 = Color32::from_rgb(15, 19, 22);
pub const PANEL: Color32 = Color32::from_rgb(32, 38, 42);
pub const LINE: Color32 = Color32::from_rgb(52, 61, 66);
pub const MINT: Color32 = Color32::from_rgb(127, 232, 197);
pub const LILAC: Color32 = Color32::from_rgb(198, 176, 255);
pub const TEXT: Color32 = Color32::from_rgb(237, 242, 244);
pub const DIM: Color32 = Color32::from_rgb(158, 172, 181);
pub const WARN: Color32 = Color32::from_rgb(255, 170, 148);
pub fn text(t: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(t).size(size).color(color)
}
pub fn setup(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, file) in [
        ("symbols", "seguisym"),
        ("normal", "segoeui"),
        ("semibold", "seguisb"),
    ] {
        if let Ok(bytes) = std::fs::read(format!("C:/Windows/Fonts/{file}.ttf")) {
            f.font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            if name == "semibold" {
                let mut fonts = f.families[&FontFamily::Proportional].clone();
                fonts.insert(0, name.into());
                f.families.insert(FontFamily::Name("title".into()), fonts);
            } else {
                f.families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, name.into());
            }
        }
    }
    if !f.families.contains_key(&FontFamily::Name("title".into())) {
        f.families.insert(
            FontFamily::Name("title".into()),
            f.families[&FontFamily::Proportional].clone(),
        );
    }
    ctx.set_fonts(f);
    let mut s = Style {
        visuals: Visuals::dark(),
        ..Default::default()
    };

    s.visuals.panel_fill = BG;
    s.visuals.window_fill = PANEL;
    s.visuals.override_text_color = Some(TEXT);
    s.visuals.extreme_bg_color = SIDE;
    s.visuals.selection.bg_fill = Color32::from_rgb(27, 98, 80);
    s.visuals.selection.stroke = Stroke::new(1.0_f32, MINT);
    s.visuals.widgets.inactive.weak_bg_fill = PANEL;
    s.visuals.widgets.hovered.weak_bg_fill = LINE;
    s.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    s.spacing.button_padding = vec2(10., 6.);
    s.spacing.item_spacing = vec2(8., 6.);
    s.text_styles
        .insert(TextStyle::Body, FontId::proportional(16.));
    s.text_styles
        .insert(TextStyle::Button, FontId::proportional(15.));
    s.text_styles
        .insert(TextStyle::Monospace, FontId::monospace(14.));
    ctx.set_style(s);
}
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}
pub fn logo(p: &Painter, c: Pos2, size: f32, color: Color32) {
    let k = size / 32.;
    for (y, len) in [(-10., 25.), (0., 19.), (10., 25.)] {
        let x = -12. - y * 0.25;
        let pts = [
            (x + 1.5, y - 3.),
            (x + len + 1.5, y - 3.),
            (x + len, y + 3.),
            (x, y + 3.),
        ]
        .map(|(u, v)| c + vec2(u * k, v * k));
        p.add(Shape::convex_polygon(pts.to_vec(), color, Stroke::NONE));
    }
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
pub fn pill(ui: &Ui, id: &str, r: Rect, label: &str, active: bool, accent: Color32) -> Response {
    let resp = mouse(ui, id, r);
    let p = ui.painter();
    p.rect_filled(
        r,
        10,
        if active {
            accent
        } else if resp.hovered() {
            LINE
        } else {
            PANEL
        },
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        title(14.),
        if active { SIDE } else { TEXT },
    );
    resp
}
pub fn message(ui: &mut Ui, s: &str) {
    use eframe::egui::text::LayoutJob;
    let mut code = false;
    for part in s.split("```") {
        if code {
            let snippet = part.trim_matches('\n');
            Frame::new()
                .inner_margin(14)
                .fill(SIDE)
                .corner_radius(9)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        Label::new(RichText::new(snippet).monospace().color(MINT))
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
                            title(19.)
                        } else if b % 2 == 1 {
                            title(16.5)
                        } else {
                            FontId::proportional(16.5)
                        };
                        job.append(
                            frag,
                            0.,
                            TextFormat {
                                font_id,
                                color: if mono { MINT } else { TEXT },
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
