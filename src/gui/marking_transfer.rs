use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use eframe::egui;

use crate::models::{
    AppWin,
    player_markings::{MarkingCommand, SaveResult, TransferOperation},
};

use super::theme;

pub struct Transfer {
    importing: bool,
    path: String,
    replace: bool,
    pending: Option<Receiver<SaveResult>>,
    result: Option<SaveResult>,
}

impl Transfer {
    pub fn new(importing: bool) -> Self {
        Self {
            importing,
            path: if importing {
                String::new()
            } else {
                "player-markings-backup.json".into()
            },
            replace: false,
            pending: None,
            result: None,
        }
    }

    fn poll_result(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err("Player markings worker is unavailable.".into()),
            Err(TryRecvError::Empty) => return,
        };
        self.result = Some(result);
        self.pending = None;
    }

    fn render(&mut self, ui: &mut egui::Ui, app: &AppWin) -> bool {
        let title = if self.importing {
            "Import Player Markings"
        } else {
            "Export Player Markings"
        };
        theme::section_heading(ui, title);

        let complete = matches!(self.result, Some(Ok(())));
        ui.add_enabled_ui(self.pending.is_none() && !complete, |ui| {
            self.render_fields(ui);
        });
        self.render_result(ui);
        ui.horizontal(|ui| self.render_buttons(ui, app, complete))
            .inner
    }

    fn render_fields(&mut self, ui: &mut egui::Ui) {
        ui.label("JSON File Path");
        ui.add(
            egui::TextEdit::singleline(&mut self.path)
                .desired_width(370.0)
                .hint_text("Path to a JSON file"),
        );
        if !self.importing {
            ui.label("The export includes your personal notes. Choose a new file path.");
            return;
        }
        ui.label("Merge adds flags and keeps existing notes on conflicts.");
        ui.checkbox(&mut self.replace, "Replace All Existing Markings and Notes");
        if self.replace {
            ui.label("Players missing from the import will lose their saved flags and notes.");
        }
    }

    fn render_result(&self, ui: &mut egui::Ui) {
        match &self.result {
            Some(Ok(())) => {
                ui.label(if self.importing {
                    "Player markings and notes imported."
                } else {
                    "Player markings and notes exported."
                });
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            None => {}
        }
    }

    fn render_buttons(&mut self, ui: &mut egui::Ui, app: &AppWin, complete: bool) -> bool {
        if !complete {
            let (label, operation) = match (self.importing, self.replace) {
                (true, true) => ("Replace All", TransferOperation::Import { replace: true }),
                (true, false) => ("Import", TransferOperation::Import { replace: false }),
                (false, _) => ("Export", TransferOperation::Export),
            };
            if ui
                .add_enabled(
                    self.pending.is_none() && !self.path.trim().is_empty(),
                    theme::secondary_button(label),
                )
                .clicked()
            {
                self.submit(app, operation);
            }
        }

        ui.add_enabled(
            self.pending.is_none(),
            theme::secondary_button(if complete { "Close" } else { "Cancel" }),
        )
        .clicked()
    }

    fn submit(&mut self, app: &AppWin, operation: TransferOperation) {
        let (reply, receiver) = mpsc::channel();
        match app.send_marking_command(MarkingCommand::Transfer {
            path: PathBuf::from(self.path.trim()),
            operation,
            reply,
        }) {
            Ok(()) => {
                self.result = None;
                self.pending = Some(receiver);
            }
            Err(error) => self.result = Some(Err(error)),
        }
    }
}

pub(super) fn show(app: &mut AppWin, ctx: &egui::Context) {
    let Some(mut transfer) = app.marking_transfer.take() else {
        return;
    };
    transfer.poll_result();

    let modal = egui::Modal::new(egui::Id::unique("player_marking_transfer"))
        .show(ctx, |ui| transfer.render(ui, app));
    if transfer.pending.is_some() || (!modal.inner && !modal.should_close()) {
        app.marking_transfer = Some(transfer);
    }
}
