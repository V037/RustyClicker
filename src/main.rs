#![windows_subsystem = "windows"]
//! `RustyClicker [--run "Flow name"] [--stop] [--minimized] [file.rustyflow]`

use eframe::egui;
use rusty_clicker::{
    app::App,
    runtime::Runtime,
    store::{Store, v1_settings_path},
    win::{self, service},
};
use std::sync::{Arc, OnceLock};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let store = Store::open();
    let instance = store.instance();
    if !service::claim_instance(&instance, &args, has("--takeover")) {
        // The running copy got our arguments.
        return;
    }

    win::be_dpi_aware();
    let loaded = store.load(v1_settings_path().as_deref());
    let window: Arc<OnceLock<egui::Context>> = Arc::default();
    let runtime = Runtime::new(loaded.settings.clone(), {
        let window = window.clone();
        move || {
            if let Some(ctx) = window.get() {
                ctx.request_repaint();
            }
        }
    });

    runtime.set_log_file(store.folder.join("activity.txt"));

    let hidden = has("--minimized") || has("--run");
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustyClicker")
            .with_inner_size(win::good_window_size(1120.0, 740.0))
            .with_min_inner_size([820.0, 520.0])
            .with_icon(icon),
        centered: true,
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            let mut on_time = win::PaintOnTime::default();
            builder.with_msg_hook(move |message| {
                // SAFETY: winit passes the message it is about to handle.
                on_time.before_message(unsafe { &*message.cast() });
                false
            });
        })),
        ..Default::default()
    };
    let result = eframe::run_native(
        "RustyClicker",
        options,
        Box::new(move |cc| {
            let _ = window.set(cc.egui_ctx.clone());
            win::find_main_window();
            let mut app = App::new(
                &cc.egui_ctx,
                store,
                runtime.clone(),
                loaded.settings,
                loaded.flows,
            );
            loaded.notes.into_iter().for_each(|note| app.note(note));
            service::start(&instance, {
                let runtime = runtime.clone();
                move |event| runtime.on_event(event)
            });
            if hidden {
                app.start_hidden(args);
            } else if !args.is_empty() {
                runtime.on_args(&args);
            }
            Ok(Box::new(app))
        }),
    );
    service::shut_down();
    if let Err(error) = result {
        win::message_box(&format!(
            "RustyClicker could not open its window.\n\nIt needs a graphics driver with OpenGL 2.\n\n{error}"
        ));
    }
}
