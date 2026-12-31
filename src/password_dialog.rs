//! Password prompt for an encrypted PDF. It stays up while `password_prompt` is set. Submitting retries
//! that document of the set with the typed password, and a wrong password brings the prompt back marked as wrong.

use eframe::egui;

use crate::app::PdfReaderApp;

impl PdfReaderApp {
    /// Modal prompt asking for the password of an encrypted PDF.
    pub(crate) fn password_dialog(&mut self, ctx: &egui::Context) {
        let Some(prompt) = self.password_prompt.as_mut() else {
            return;
        };
        let mut submit = false;
        egui::Window::new(self.language.tr("パスワード", "Password"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .constrain_to(crate::platform::top_inset::dialog_bounds(
                ctx,
                self.toolbar_rect.map(|rect| rect.max.y),
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(self.language.tr(
                    "このPDFはパスワードで保護されています",
                    "This PDF is protected by a password",
                ));
                if prompt.wrong {
                    ui.colored_label(
                        egui::Color32::RED,
                        self.language
                            .tr("パスワードが違います", "Incorrect password"),
                    );
                }
                let response = ui.add(egui::TextEdit::singleline(&mut prompt.input).password(true));
                // Focus the field as soon as the prompt appears,
                // so typing (and the Android keyboard) starts
                // without a tap. Only when nothing else holds
                // focus, so it does not steal it back later.
                if !response.has_focus() && ui.ctx().memory(|memory| memory.focused().is_none()) {
                    response.request_focus();
                }
                let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(self.language.tr("開く", "Open")).clicked() || enter {
                    submit = true;
                }
            });
        if submit && let Some(prompt) = self.password_prompt.take() {
            self.submit_password(prompt.doc_id, prompt.input);
        }
    }

    /// Prints every loaded file as its own job through the OS
    /// print path.
    pub(crate) fn print_loaded_documents(&mut self) {
        let paths: Vec<_> = self
            .documents
            .iter()
            .filter(|entry| matches!(entry.state, crate::app::DocState::Loaded { .. }))
            .map(|entry| entry.path.clone())
            .collect();
        for path in &paths {
            match crate::platform::print::print_pdf(path) {
                Ok(Some(message)) => self.set_status(message, false),
                Ok(None) => {}
                Err(message) => {
                    // Not transient: the full error stays readable
                    // until replaced.
                    self.set_status(message, false);
                }
            }
        }
    }

    /// Warning shown before printing when a loaded PDF is
    /// password-protected: printing hands the file itself to
    /// the OS, which cannot open it without the password.
    pub(crate) fn print_password_dialog(&mut self, ctx: &egui::Context) {
        if !self.print_password_warning {
            return;
        }
        let mut print = false;
        let mut cancel = false;
        egui::Window::new(self.language.tr("印刷", "Print"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .constrain_to(crate::platform::top_inset::dialog_bounds(
                ctx,
                self.toolbar_rect.map(|rect| rect.max.y),
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(self.language.tr(
                    "パスワード付きPDFが含まれています。印刷はファイル自体をOSに渡すため、パスワード付きのものは印刷できない場合があります。",
                    "A password-protected PDF is included. Printing hands the file itself to the OS, so the protected one may not print.",
                ));
                ui.horizontal(|ui| {
                    if ui.button(self.language.tr("印刷する", "Print anyway")).clicked() {
                        print = true;
                    }
                    if ui.button(self.language.tr("キャンセル", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if print {
            self.print_password_warning = false;
            self.print_loaded_documents();
        } else if cancel {
            self.print_password_warning = false;
        }
    }
}
