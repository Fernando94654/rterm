mod config;
mod editor;
mod keys;
mod pane;
mod picker;
mod split;
mod theme;
mod window;

use gtk::{gio, glib, prelude::*};
use std::path::PathBuf;
use std::rc::Rc;
use window::{show_errors, Win};

const APP_ID: &str = "dev.rterm.Rterm";

fn main() -> glib::ExitCode {
    // A custom config dir runs as its own process so it never mixes with the shared instance.
    let args: Vec<String> = std::env::args().collect();
    let custom = args.iter().enumerate().find_map(|(i, a)| {
        a.strip_prefix("--config=").map(String::from).or_else(|| {
            (a == "--config" || a == "-c").then(|| args.get(i + 1).cloned()).flatten()
        })
    });
    if let Some(dir) = &custom {
        let _ = config::CONFIG_DIR.set(config::expand_home(dir));
    }
    if args.iter().any(|a| a == "--list-setups" || a == "-l") {
        for (name, desc) in config::list_setups() {
            println!("{name:<20} {desc}");
        }
        return glib::ExitCode::SUCCESS;
    }
    let mut flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE;
    if custom.is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    set_renderer();

    let app = gtk::Application::new(Some(APP_ID), flags);
    app.add_main_option("setup", glib::Char::from(b's'), glib::OptionFlags::NONE, glib::OptionArg::String, "Open a setup by name", Some("NAME"));
    app.add_main_option("list-setups", glib::Char::from(b'l'), glib::OptionFlags::NONE, glib::OptionArg::None, "List available setups", None);
    app.add_main_option("config", glib::Char::from(b'c'), glib::OptionFlags::NONE, glib::OptionArg::String, "Use another config directory (separate process)", Some("DIR"));
    app.connect_command_line(handle_command_line);
    app.run()
}

// The cairo renderer avoids loading GPU drivers, which cuts memory use by ~5x.
fn set_renderer() {
    if std::env::var_os("GSK_RENDERER").is_some() {
        return;
    }
    let renderer = config::load().0.renderer;
    if !renderer.is_empty() && renderer != "auto" {
        // SAFETY: called at the start of main, before GTK or any other thread starts.
        unsafe { std::env::set_var("GSK_RENDERER", &renderer) };
        pane::STRIP_RENDERER_ENV.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn handle_command_line(app: &gtk::Application, cmd: &gio::ApplicationCommandLine) -> glib::ExitCode {
    let opts = cmd.options_dict();

    // Reload config on every invocation so edits apply to new windows.
    let (cfg, mut errs) = config::load();
    theme::install_css(&cfg);
    errs.extend(keys::bindings(&cfg).1);
    let cfg = Rc::new(cfg);

    let cwd: Option<String> = cmd.cwd().and_then(|p: PathBuf| p.to_str().map(String::from));
    let win = Win::new(app, cfg);
    match opts.lookup::<String>("setup").ok().flatten() {
        Some(name) => match config::load_setup(&name) {
            Ok(setup) => win.open_setup(&setup, cwd, false),
            Err(e) => {
                errs.push(e);
                win.new_tab(cwd);
            }
        },
        None => win.new_tab(cwd),
    }
    win.present();
    show_errors(&win.window, &errs);
    glib::ExitCode::SUCCESS
}
