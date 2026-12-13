//! Shared per-player drafts for the details panel and floating details windows.
use crate::models::{
    AppWin,
    player_markings::{MarkingCommand, SaveResult},
    steamid::SteamID,
};
use eframe::egui::{self, Ui};
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, TryRecvError},
};

#[derive(Clone, Default)]
struct NoteEditor {
    text: String,
    pending: Option<Arc<Mutex<Receiver<SaveResult>>>>,
    error: Option<String>,
}

pub(super) fn show(app: &AppWin, ui: &mut Ui, steamid: SteamID) {
    ui.heading("Notes");
    let key = egui::Id::unique(("player_note_draft", steamid.to_u64()));
    let mut editor = ui
        .ctx()
        .data(|data| data.get_temp::<NoteEditor>(key))
        .unwrap_or_default();
    editor.poll_save_reply();
    editor.sync_saved_note(app, steamid);

    let changed = ui
        .add(
            egui::TextEdit::multiline(&mut editor.text)
                .id(ui.scope_id().with(("player_note", steamid.to_u64())))
                .hint_text("Why you flagged this player, or anything else to remember…")
                .desired_rows(5)
                .desired_width(f32::INFINITY),
        )
        .changed();
    let retry = if let Some(error) = &editor.error {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("Notes not saved: {error}"),
        );
        ui.add(super::theme::secondary_button("Retry Saving Notes"))
            .clicked()
    } else {
        false
    };
    // Queue every edit in order, including a correction back to the previous saved text.
    if changed || retry {
        editor.queue_save(app, steamid);
    }
    ui.ctx().data_mut(|data| data.insert_temp(key, editor));
}

impl NoteEditor {
    fn poll_save_reply(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = pending.lock().expect("Note reply lock poisoned").try_recv();
        match result {
            Ok(result) => {
                self.pending = None;
                self.error = result.err();
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.error = Some("Player markings worker is unavailable.".into());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn sync_saved_note(&mut self, app: &AppWin, steamid: SteamID) {
        if self.pending.is_some() || self.error.is_some() {
            return;
        }
        let markings = app.markings.snapshot();
        let saved = markings
            .get(&steamid.to_u64())
            .map_or("", |marking| marking.note.as_str());
        if self.text != saved {
            self.text = saved.to_owned();
        }
    }

    fn queue_save(&mut self, app: &AppWin, steamid: SteamID) {
        let (reply, receiver) = mpsc::channel();
        let result = app.send_marking_command(MarkingCommand::SaveNote {
            steamid,
            note: self.text.clone(),
            reply,
        });
        match result {
            Ok(()) => {
                self.pending = Some(Arc::new(Mutex::new(receiver)));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{player_profile::test_app, steamid::MIN_STEAMID64};

    #[test]
    fn pending_and_failed_saves_keep_the_note_draft_for_retry() {
        let fixture = test_app();
        let (sender, commands) = mpsc::channel();
        fixture.bus.lock().unwrap().marking_commands = Some(sender);
        let app = AppWin::new(&fixture.app_settings, &fixture.bus, Arc::clone(&fixture.db));
        let steamid = SteamID::from_u64(MIN_STEAMID64 + 1);
        app.markings.save_note(steamid, "Saved".into()).unwrap();

        let mut editor = NoteEditor::default();
        editor.sync_saved_note(&app, steamid);
        assert_eq!(editor.text, "Saved");
        editor.text = "Draft".into();

        for result in [Err("Write failed".to_owned()), Ok(())] {
            editor.queue_save(&app, steamid);
            let MarkingCommand::SaveNote {
                steamid: target,
                note,
                reply,
            } = commands.try_recv().unwrap()
            else {
                panic!("Expected a note save");
            };
            assert_eq!(target, steamid);
            assert_eq!(note, "Draft");
            editor.poll_save_reply();
            editor.sync_saved_note(&app, steamid);
            assert!(editor.pending.is_some());
            assert_eq!(editor.text, "Draft");

            if result.is_ok() {
                app.markings.save_note(steamid, note).unwrap();
            }
            let expected_error = result.as_ref().err().cloned();
            reply.send(result).unwrap();
            editor.poll_save_reply();
            editor.sync_saved_note(&app, steamid);
            assert!(editor.pending.is_none());
            assert_eq!(editor.error, expected_error);
            assert_eq!(editor.text, "Draft");
        }

        app.markings.save_note(steamid, "Updated".into()).unwrap();
        editor.sync_saved_note(&app, steamid);
        assert_eq!(editor.text, "Updated");
    }
}
