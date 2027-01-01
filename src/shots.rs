//! Pictures for the README. Draws the real interface off screen, filled with
//! invented chats in a temporary profile. It opens no window and reads no user data.
//! `cargo test --release --bin emancipated readme_pictures -- --ignored`
use super::*;
use egui::{TextureId, epaint::Primitive};
use std::{collections::HashMap, path::Path};

const SCALE: f32 = 1.5;
type Pixels = (usize, Vec<Color32>);

/// Draw egui's triangles into RGBA pixels, blending as its own shader does.
fn paint(
    ctx: &Context,
    textures: &mut HashMap<TextureId, Pixels>,
    out: egui::FullOutput,
    size: Vec2,
    bg: Color32,
) -> Vec<u8> {
    for (id, delta) in &out.textures_delta.set {
        let egui::ImageData::Color(img) = &delta.image;
        let [w, h] = img.size;
        match delta.pos {
            None => {
                textures.insert(*id, (w, img.pixels.clone()));
            }
            Some([x, y]) => {
                let (stride, px) = textures.get_mut(id).unwrap();
                for row in 0..h {
                    let at = (y + row) * *stride + x;
                    px[at..at + w].copy_from_slice(&img.pixels[row * w..][..w]);
                }
            }
        }
    }
    let (w, h) = ((size.x * SCALE) as usize, (size.y * SCALE) as usize);
    let mut screen = vec![bg.to_array().map(f32::from); w * h];
    for prim in ctx.tessellate(out.shapes, SCALE) {
        let Primitive::Mesh(mesh) = prim.primitive else {
            continue;
        };
        let Some((stride, px)) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let (tw, th) = (*stride, px.len() / stride);
        let clip = prim.clip_rect * SCALE;
        for t in mesh.indices.chunks(3) {
            let v = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
            let p = v.map(|v| v.pos.to_vec2() * SCALE);
            let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
            let area = cross(p[1] - p[0], p[2] - p[0]);
            if area == 0. {
                continue;
            }
            let span = |f: fn(&Vec2) -> f32, lo: f32, hi: f32, max: usize| {
                let (a, b) = p
                    .iter()
                    .map(f)
                    .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
                (
                    a.max(lo).floor().max(0.) as usize,
                    (b.min(hi).ceil().max(0.) as usize).min(max),
                )
            };
            let (x0, x1) = span(|v| v.x, clip.left(), clip.right(), w);
            let (y0, y1) = span(|v| v.y, clip.top(), clip.bottom(), h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = vec2(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(at.to_pos2()) {
                        continue;
                    }
                    let mut k = [0.; 3];
                    let inside = (0..3).all(|i| {
                        let (a, b) = (p[(i + 1) % 3], p[(i + 2) % 3]);
                        k[i] = cross(b - a, at - a) / area;
                        // A shared edge belongs to one of its two triangles.
                        let e = (b - a) * area.signum();
                        k[i] > 0. || k[i] == 0. && (e.y < 0. || e.y == 0. && e.x > 0.)
                    });
                    if !inside {
                        continue;
                    }
                    let mix = |f: &dyn Fn(usize) -> f32| (0..3).map(|i| k[i] * f(i)).sum::<f32>();
                    let u = (mix(&|i| v[i].uv.x) * tw as f32 - 0.5).clamp(0., tw as f32 - 1.);
                    let q = (mix(&|i| v[i].uv.y) * th as f32 - 0.5).clamp(0., th as f32 - 1.);
                    let (fu, fq) = (u.fract(), q.fract());
                    let texel = |dx: usize, dy: usize| {
                        px[(q as usize + dy).min(th - 1) * tw + (u as usize + dx).min(tw - 1)]
                            .to_array()
                    };
                    let near = [texel(0, 0), texel(1, 0), texel(0, 1), texel(1, 1)];
                    let share = [
                        (1. - fu) * (1. - fq),
                        fu * (1. - fq),
                        (1. - fu) * fq,
                        fu * fq,
                    ];
                    let ink: [f32; 4] = std::array::from_fn(|c| {
                        let tex = (0..4)
                            .map(|n| share[n] * f32::from(near[n][c]))
                            .sum::<f32>();
                        tex * mix(&|i| f32::from(v[i].color.to_array()[c])) / 255.
                    });
                    let under = &mut screen[y * w + x];
                    for c in 0..4 {
                        under[c] = ink[c] + under[c] * (1. - ink[3] / 255.);
                    }
                }
            }
        }
    }
    screen
        .iter()
        .flatten()
        .map(|v| v.round().clamp(0., 255.) as u8)
        .collect()
}

struct Stage {
    ctx: Context,
    textures: HashMap<TextureId, Pixels>,
    app: App,
    // Kept so that nothing the app asks for is ever answered.
    _jobs: mpsc::Receiver<Job>,
    _replies: mpsc::Sender<Reply>,
}
impl Stage {
    fn new(dir: &Path, light: bool) -> Self {
        let ctx = Context::default();
        setup(&ctx);
        ctx.set_pixels_per_point(SCALE);
        let (tx, jobs) = mpsc::channel();
        let (replies, rx) = mpsc::channel();
        let mut app = App::with_channels(dir.to_path_buf(), tx, rx);
        app.catalog.ready = [true; MODELS.len()];
        app.model = 1;
        app.effort = 1;
        app.focus = false;
        app.data.light = light;
        app.data.nickname = "Alex".into();
        app.data.projects = vec![Project {
            id: 1,
            name: "Garden shop".into(),
            instructions: String::new(),
        }];
        app.data.chats = chats();
        apply_theme(&ctx, light, app.pal().accent);
        Self {
            ctx,
            textures: HashMap::new(),
            app,
            _jobs: jobs,
            _replies: replies,
        }
    }
    fn shoot(&mut self, name: &str, size: Vec2, draw: impl Fn(&mut App, &Context)) {
        let bg = self.app.pal().page;
        for frame in 0..30 {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(f64::from(frame) * 0.1),
                ..Default::default()
            };
            let out = self.ctx.run(raw, |ctx| draw(&mut self.app, ctx));
            let last = frame == 29;
            // Every frame can update the font texture. Only the last one is drawn.
            let out = if last {
                out
            } else {
                egui::FullOutput {
                    shapes: vec![],
                    ..out
                }
            };
            let px = paint(
                &self.ctx,
                &mut self.textures,
                out,
                if last { size } else { Vec2::ZERO },
                bg,
            );
            if last {
                let mut file = format!(
                    "{} {}\n",
                    (size.x * SCALE) as usize,
                    (size.y * SCALE) as usize
                )
                .into_bytes();
                file.extend(px);
                std::fs::write(folder_out().join(format!("{name}.rgba")), file).unwrap();
            }
        }
    }
    fn window(&mut self, name: &str) {
        self.shoot(name, vec2(1240., 800.), |a, ctx| {
            let mut frame = eframe::Frame::_new_kittest();
            eframe::App::update(a, ctx, &mut frame);
        });
    }
}
fn folder_out() -> PathBuf {
    PathBuf::from(std::env::var_os("EMANCIPATED_SHOTS").expect("Set EMANCIPATED_SHOTS to a folder"))
}
fn turn(user: &str, answer: &str) -> Turn {
    Turn {
        user: user.into(),
        answer: answer.into(),
        model: 1,
        effort: 1,
        ..Default::default()
    }
}
fn act(tool: &str, detail: &str, result: &str) -> Step {
    Step {
        tool: tool.into(),
        detail: detail.into(),
        result: result.into(),
        ..Default::default()
    }
}
fn chats() -> Vec<Chat> {
    let chat = |id, title: &str, project, turns| Chat {
        id,
        title: title.into(),
        project,
        turns,
        ..Default::default()
    };
    let mut photos = chat(
        3,
        "Sort the harbor photos",
        0,
        vec![Turn {
            steps: vec![
                act(
                    "list",
                    r"C:\Demo\Harbor",
                    "IMG_2041.jpg\nIMG_2042.jpg\nIMG_2043.jpg\nnotes.txt",
                ),
                act(
                    "run",
                    r#"Get-ChildItem *.jpg | Group-Object { $_.LastWriteTime.ToString("yyyy-MM-dd") }"#,
                    "2026-06-12   18 files\n2026-06-13   24 files",
                ),
                act(
                    "write",
                    "C:\\Demo\\Harbor\\summary.md\n\n# Harbor trip\n- 12 June: 18 photos, morning market\n- 13 June: 24 photos, boat tour",
                    "Saved 104 bytes",
                ),
            ],
            ..turn(
                "Sort these photos by day and write me a short summary.",
                "Done. I grouped **42 photos** into two days and saved a summary next to them.\n\n- **12 June:** 18 photos\n- **13 June:** 24 photos\n\nNothing was moved or deleted. Want me to put each day in its own folder?",
            )
        }],
    );
    photos.agent = true;
    photos.cwd = r"C:\Demo\Harbor".into();
    vec![
        chat(
            1,
            "Three days in Lisbon",
            0,
            vec![turn(
                "Plan three relaxed days in Lisbon in May. I like food, viewpoints and trams.",
                "Here is an easy plan with one main area a day, so you never rush.\n\n- **Day 1, Alfama:** a slow walk uphill, São Jorge Castle, then grilled fish and fado.\n- **Day 2, Belém:** the tower early, warm pastéis de nata, sunset by the river.\n- **Day 3, markets:** Time Out Market, LX Factory, then Miradouro da Senhora do Monte.\n\n### Good to know\n\n- **Trams:** ride the 28 before 9 am, when it is quiet.\n- **Weather:** May is usually mild and dry. Bring a light layer.\n- **Shoes:** the hills are steep and the stones are smooth.\n\nWould you like restaurant ideas near each stop?",
            )],
        ),
        chat(
            2,
            "Rust: tidy a word counter",
            0,
            vec![turn(
                "Make this shorter: count how often each word appears in a string, in Rust.",
                "The entry API does the lookup and the insert in one step:\n\n```rust\nuse std::collections::HashMap;\n\nfn count(text: &str) -> HashMap<String, usize> {\n    let mut seen = HashMap::new();\n    for word in text.split_whitespace() {\n        *seen.entry(word.to_lowercase()).or_insert(0) += 1;\n    }\n    seen\n}\n```\n\n**Why it works**\n\n1. `split_whitespace` skips repeated spaces and line breaks.\n2. `to_lowercase` counts \"The\" and \"the\" as one word.\n3. `or_insert(0)` starts new words at zero before adding one.\n\nIt runs in linear time and reads the text only once.",
            )],
        ),
        photos,
        chat(
            4,
            "Spring newsletter ideas",
            1,
            vec![turn("Three subject lines?", "1. Your balcony called")],
        ),
        chat(
            5,
            "Watering guide for herbs",
            1,
            vec![turn("Basil?", "Water when the top is dry.")],
        ),
        chat(
            6,
            "Explain tides simply",
            0,
            vec![turn("Why two tides?", "The Moon pulls on both sides.")],
        ),
        chat(
            7,
            "Birthday dinner for six",
            0,
            vec![turn("Menu?", "Start with a lemon risotto.")],
        ),
    ]
}

#[test]
#[ignore = "Writes README pictures to EMANCIPATED_SHOTS"]
fn readme_pictures() {
    let dir = std::env::temp_dir().join(format!("emancipated-shots-{}", std::process::id()));
    let mut s = Stage::new(&dir, false);
    s.window("home");
    for (i, name) in [(0, "chat"), (2, "agent")] {
        s.app.active = Some(i);
        s.app.agent = s.app.data.chats[i].agent;
        s.window(name);
    }
    s.app.active = None;
    s.app.agent = false;
    s.app.dialog = Some(Dialog::Models);
    s.window("models");
    s.app.dialog = None;
    for (name, index, size, count, prompt) in [
        (
            "studio",
            4,
            [1024, 1024],
            1,
            "A lighthouse on a rocky coast at golden hour, waves below, film photo",
        ),
        (
            "video",
            5,
            [832, 480],
            81,
            "A golden retriever puppy runs across a sunny beach toward the camera, waves rolling behind it",
        ),
    ] {
        let rgba = std::fs::read(folder_out().join(format!("{name}-source.rgba"))).unwrap();
        s.app.studio = Some(studio::Studio::staged(index, prompt, rgba, size, count));
        s.window(name);
    }
    s.app
        .studio
        .as_mut()
        .unwrap()
        .ask_import(r"C:\Demo\watercolor-style.safetensors");
    s.window("import");
    s.app.studio = None;

    // Freebird's bar as it looks at work. The desktop behind it is drawn by docs/readme_pictures.py.
    s.app.data.brain = 1;
    s.app.clouds = [true, true];
    s.app.dialog = Some(Dialog::Freebird);
    s.window("freebird-setup");
    s.app.dialog = None;
    s.app.free = Some(Free {
        proposal: None,
        session: freebird::Session::begin(
            || Err("off".into()),
            false,
            Default::default(),
            true,
            || {},
        ),
        status: String::new(),
        asking: false,
        busy: false,
        old: None,
        previous_size: Vec2::ZERO,
        region: None,
        original_big: Some(0),
        original_small: 0,
        draft: String::new(),
    });
    s.app.input = "How do I crop?".into();
    s.shoot("freebird", BAR, |a, ctx| {
        CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| a.freebird_bar(ui));
    });
    s.app.free = None;

    let mut s = Stage::new(&dir.join("light"), true);
    s.app.active = Some(1);
    s.window("light");
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}
