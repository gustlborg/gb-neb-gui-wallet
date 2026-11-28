//! NEB Wallet: a desktop wallet for NEB (Neural Engine Byte).
//!
//! Keys, key file encryption, coin selection, signing and the transaction format come from the official `neb-wallet`
//! library of NEB 1.0.11; this program adds the window, a careful handling of the key file, HTTPS to the project's public
//! node, the review of every payment before it is signed, and the history from an explorer.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod clip;
mod config;
#[cfg(feature = "demo")]
mod demo;
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(test)]
mod e2e;
mod explorer;
mod i18n;
mod journal;
mod keyfile;
mod licences;
mod net;
mod node;
mod sky;
mod theme;
mod tx;
mod ui_main;
mod ui_start;
mod widgets;

use std::sync::Arc;

use eframe::egui;

use app::{App, Screen};

impl eframe::App for App {
    /// Runs every frame, and also while the window is minimized or hidden: results of background tasks and the
    /// auto-lock are handled here, never only when something is drawn.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _ = ctx;
        self.poll_events();
        self.tick();
        #[cfg(feature = "demo")]
        self.demo_frame(ctx);
    }

    #[cfg(feature = "demo")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.demo_input(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.theme_applied != Some(self.settings.theme) {
            theme::apply(ui.ctx(), &self.p);
            self.theme_applied = Some(self.settings.theme);
        }
        let screen = std::mem::replace(&mut self.screen, Screen::Taken);
        let mut screen = screen;
        let next = match &mut screen {
            Screen::Start => self.start_ui(ui),
            Screen::Create(f) => self.create_ui(ui, f),
            Screen::Unlock(f) => self.unlock_ui(ui, f),
            Screen::Backup(f) => self.backup_ui(ui, f),
            Screen::Main if self.session.is_some() => {
                self.main_ui(ui);
                None
            }
            Screen::Main => Some(Screen::Start),
            Screen::Taken => Some(Screen::Start),
        };
        self.licences_modal(&ui.ctx().clone());
        // a task of this frame may have chosen a screen of its own (lock, open a file): that one wins
        if matches!(self.screen, Screen::Taken) {
            self.screen = next.unwrap_or(screen);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(s) = &self.session {
            let _ = s.journal().save();
        }
        if let Some(c) = self.secret_clip.take() {
            c.clear();
        }
    }
}

/// Keeps the secrets of this process out of core dumps and away from other processes of the user (Linux).
fn harden_process() {
    #[cfg(target_os = "linux")]
    // SAFETY: prctl(PR_SET_DUMPABLE, 0) and setrlimit(RLIMIT_CORE, 0) take plain integers and a pointer to a local
    // struct that lives for the call; they change only this process's own attributes.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        let zero = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &zero);
    }
}

fn main() -> eframe::Result {
    harden_process();
    #[cfg(target_os = "linux")]
    desktop::register(config::Dirs::portable());
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png")).expect("icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NEB Wallet")
            .with_app_id("neb-gui-wallet") // = desktop::APP_ID, the name of the desktop entry on Linux
            .with_inner_size([1200.0, 820.0])
            .with_min_inner_size([980.0, 660.0])
            .with_icon(Arc::new(icon)),
        persist_window: false,
        ..Default::default()
    };
    #[cfg(feature = "screenshot")]
    let options = eframe::NativeOptions { renderer: eframe::Renderer::Glow, ..options };
    eframe::run_native("NEB Wallet", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
