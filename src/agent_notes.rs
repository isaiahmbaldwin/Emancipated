use super::*;
use emancipated::notebook::{Entry, TEMPLATES, TYPES, now};
#[derive(Default)]
pub(super) struct Editor {
    item: Entry,
    edit: Option<usize>,
    message: String,
    reset: bool,
}
impl App {
    pub(super) fn review_notes(&mut self, ui: &mut Ui, c: Palette) {
        ui.add_space(12.);
        ui.label(text("Agent notebook", 16., c.ink).font(title(16.)));
        if self.private.is_some() || self.studio.is_some() {
            ui.label("Return to a regular chat to manage Agent notes.");
            return;
        }
        let project = self.project().map_or(0, |p| p.id);
        let scope = self
            .project()
            .map_or("Chats outside projects", |p| p.name.as_str())
            .to_owned();
        ui.label(text(format!("Scope · {scope}"), 14., c.accent));
        let source = self
            .chat()
            .filter(|chat| {
                chat.agent
                    && !self.busy
                    && chat.turns.last().is_some_and(|t| {
                        plan(t.model).is_none() && !t.answer.trim().is_empty() && !t.limited
                    })
            })
            .map(|chat| {
                let words = emancipated::learned::words(&chat.turns.last().unwrap().user);
                let matching =
                    |terms: &[&str]| words.iter().any(|word| terms.contains(&word.as_str()));
                let pattern = if matching(&["compare", "versus", "comparison", "differences"]) {
                    1
                } else if matching(&["checklist", "plan", "organize", "steps"]) {
                    2
                } else {
                    0
                };
                (chat.id, pattern)
            });
        let book = &mut self.data.notebook;
        let ed = &mut self.notebook_editor;
        if ed.item.project != project {
            *ed = Editor::default();
            ed.item.project = project;
        }
        let mut changed = ui
            .checkbox(
                &mut book.enabled,
                "Use reviewed notes with local Agent requests",
            )
            .changed();
        ui.label(text("Relevant notes expire after 90 days. They are excluded from cloud, private and automatic actions. Save only non-sensitive information.",13.,c.dim));
        if book.enabled {
            if let Some((id, pattern)) = source
                && ui
                    .button("Review a skill from the last successful task")
                    .clicked()
            {
                ed.item = Entry {
                    project,
                    kind: 4,
                    source: Some(id),
                    value: TEMPLATES[pattern].into(),
                    ..Default::default()
                };
                ed.edit = None;
            }
            ComboBox::from_id_salt("note-type")
                .selected_text(TYPES[ed.item.kind])
                .show_ui(ui, |ui| {
                    for (i, label) in TYPES.iter().enumerate() {
                        if ui.selectable_value(&mut ed.item.kind, i, *label).changed() {
                            ed.item.value = if i == 4 {
                                TEMPLATES[0].into()
                            } else {
                                String::new()
                            };
                        }
                    }
                });
            ui.add(field(&mut ed.item.key, "Topic · e.g. calendar", 1, c).char_limit(80));
            if ed.item.kind == 4 {
                ui.label("Choose the pattern that worked. No actions or task contents are copied.");
                for t in TEMPLATES {
                    ui.radio_value(&mut ed.item.value, t.into(), t);
                }
            } else {
                ui.add(
                    field(&mut ed.item.value, "One reviewed fact or preference", 2, c)
                        .char_limit(460),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Approve and save").clicked() {
                    if book.approve(ed.item.clone(), ed.edit, now()) {
                        *ed = Editor::default();
                        ed.item.project = project;
                        changed = true;
                    } else {
                        ed.message = "Use a short topic and a single non-sensitive line.".into();
                    }
                }
                if ui.button("Discard draft").clicked() {
                    *ed = Editor::default();
                    ed.item.project = project;
                }
            });
        }
        let t = now();
        let mut forget = None;
        let mut apply = None;
        for (idx, n) in book
            .entries
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, n)| n.project == project)
        {
            ui.push_id(idx, |ui| {
                ui.separator();
                ui.label(text(
                    format!("{} · {}", TYPES.get(n.kind).unwrap_or(&"Note"), n.key),
                    14.,
                    c.ink,
                ));
                ui.label(&n.value);
                let origin = n
                    .source
                    .map_or_else(|| "Manual".into(), |id| format!("Chat {id}"));
                ui.label(text(
                    format!(
                        "{origin} · reviewed {} days ago · {}",
                        t.saturating_sub(n.reviewed) / 86400,
                        if n.expired(t) { "Stale" } else { "Current" }
                    ),
                    13.,
                    c.dim,
                ));
                ui.horizontal_wrapped(|ui| {
                    if book.enabled && ui.button("Edit").clicked() {
                        ed.item = n.clone();
                        ed.edit = Some(idx);
                        ed.message.clear();
                    }
                    if ui.button("Forget").clicked() {
                        forget = Some(idx);
                    }
                    if book.enabled
                        && n.kind == 4
                        && !n.expired(t)
                        && TEMPLATES.contains(&n.value.as_str())
                        && ui
                            .add_enabled(
                                !self.busy && self.input.is_empty() && plan(self.model).is_none(),
                                Button::new("Use as draft"),
                            )
                            .clicked()
                    {
                        apply = Some(n.value.clone());
                    }
                });
            });
        }
        if let Some(idx) = forget {
            book.entries.remove(idx);
            *ed = Editor::default();
            changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Export plaintext JSON").clicked() {
                let dir =
                    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Emancipated");
                let path = dir.join(format!("agent-notes-{project}-{t}.json"));
                let rows: Vec<_> = book
                    .entries
                    .iter()
                    .filter(|n| n.project == project)
                    .collect();
                let result = std::fs::File::create_new(&path).and_then(|f| {
                    serde_json::to_writer_pretty(f, &rows).map_err(std::io::Error::other)
                });
                ed.message = if result.is_ok() {
                    format!("Exported to {}", path.display())
                } else {
                    "Could not create export.".into()
                };
            }
            if ui
                .button(if ed.reset {
                    "Confirm reset"
                } else {
                    "Reset this scope"
                })
                .clicked()
            {
                if ed.reset {
                    book.reset(project);
                    *ed = Editor::default();
                    changed = true;
                } else {
                    ed.reset = true;
                }
            }
            if ed.reset && ui.button("Cancel").clicked() {
                ed.reset = false;
            }
        });
        ui.label(&ed.message);
        if changed {
            self.store();
        }
        if let Some(value) = apply {
            self.dialog = None;
            self.reset_input(ui.ctx());
            self.input = value;
        }
    }
}
