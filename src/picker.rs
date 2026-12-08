use crate::config;
use crate::editor::{ask_text, confirm};
use crate::window::{show_errors, Win};
use gtk::{glib, prelude::*};
use std::rc::Rc;

struct Picker {
    dialog: gtk::Window,
    list: gtk::ListBox,
    search: gtk::SearchEntry,
    win: std::rc::Weak<Win>,
}

// Opens the setup manager: open, edit, create, rename and delete setups.
pub fn open(win: &Rc<Win>) {
    let dialog = gtk::Window::builder()
        .title("Setups")
        .modal(true)
        .transient_for(&win.window)
        .default_width(520)
        .default_height(400)
        .build();
    dialog.add_css_class("rterm-picker");
    let search = gtk::SearchEntry::builder().placeholder_text("Type to filter setups…").build();
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Browse);
    let p = Rc::new(Picker { dialog: dialog.clone(), list: list.clone(), search: search.clone(), win: Rc::downgrade(win) });
    p.fill();

    let s = search.clone();
    list.set_filter_func(move |row| {
        let q = s.text().to_lowercase();
        q.is_empty() || row.widget_name().to_lowercase().contains(&q)
    });
    let pp = p.clone();
    search.connect_search_changed(move |_| {
        pp.list.invalidate_filter();
        pp.select_first();
    });

    let scroller = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    scroller.add_css_class("frame");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let button = |label: &str, f: fn(&Rc<Picker>)| {
        let b = gtk::Button::with_label(label);
        let pp = p.clone();
        b.connect_clicked(move |_| f(&pp));
        buttons.append(&b);
        b
    };
    button("New", Picker::new_setup);
    button("Edit", Picker::edit);
    button("Rename", Picker::rename);
    button("Delete", Picker::delete);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    buttons.append(&spacer);
    let open_btn = button("Open", Picker::open_selected);
    open_btn.add_css_class("suggested-action");

    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 8);
    vbox.set_margin_top(10);
    vbox.set_margin_bottom(10);
    vbox.set_margin_start(10);
    vbox.set_margin_end(10);
    vbox.append(&search);
    vbox.append(&scroller);
    vbox.append(&buttons);
    dialog.set_child(Some(&vbox));

    let pp = p.clone();
    list.connect_row_activated(move |_, _| pp.open_selected());
    let pp = p.clone();
    search.connect_activate(move |_| pp.open_selected());
    let d = dialog.downgrade();
    search.connect_stop_search(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    let pp = p.clone();
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        use gtk::gdk::Key;
        let step: i32 = match key {
            Key::Down => 1,
            Key::Up => -1,
            _ => return glib::Propagation::Proceed,
        };
        let visible = pp.visible_rows();
        let cur = pp.list.selected_row().and_then(|r| visible.iter().position(|v| *v == r));
        let next = match cur {
            Some(i) => (i as i32 + step).clamp(0, visible.len() as i32 - 1) as usize,
            None => 0,
        };
        if let Some(r) = visible.get(next) {
            pp.list.select_row(Some(r));
        }
        glib::Propagation::Stop
    });
    search.add_controller(keys);

    dialog.present();
    search.grab_focus();
}

impl Picker {
    fn fill(&self) {
        while let Some(r) = self.list.row_at_index(0) {
            self.list.remove(&r);
        }
        let setups = config::list_setups();
        if setups.is_empty() {
            let msg = "No setups yet.\nArrange panes, then right-click → \"Save layout as setup…\", or press New.";
            self.list.set_placeholder(Some(&gtk::Label::new(Some(msg))));
        }
        for (name, desc) in &setups {
            let text = if desc.is_empty() { name.clone() } else { format!("{name}  —  {desc}") };
            let label = gtk::Label::builder().label(&text).xalign(0.0).build();
            let row = gtk::ListBoxRow::builder().child(&label).name(name.as_str()).build();
            self.list.append(&row);
        }
        self.select_first();
    }

    fn visible_rows(&self) -> Vec<gtk::ListBoxRow> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(r) = self.list.row_at_index(i) {
            if r.is_child_visible() {
                out.push(r);
            }
            i += 1;
        }
        out
    }

    fn select_first(&self) {
        if let Some(r) = self.visible_rows().into_iter().next() {
            self.list.select_row(Some(&r));
        }
    }

    fn selected(&self) -> Option<String> {
        self.list
            .selected_row()
            .filter(|r| r.is_child_visible())
            .or_else(|| self.visible_rows().into_iter().next())
            .map(|r| r.widget_name().to_string())
    }

    fn open_selected(self: &Rc<Self>) {
        let (Some(name), Some(win)) = (self.selected(), self.win.upgrade()) else { return };
        self.dialog.close();
        match config::load_setup(&name) {
            Ok(setup) => win.open_setup(&setup, None, false),
            Err(e) => show_errors(&win.window, &[e]),
        }
    }

    // Opens the setup in a new window without running its commands.
    fn edit(self: &Rc<Self>) {
        let (Some(name), Some(win)) = (self.selected(), self.win.upgrade()) else { return };
        let Some(app) = win.window.application() else { return };
        match config::load_setup(&name) {
            Ok(setup) => {
                self.dialog.close();
                let w = Win::new(&app, win.cfg.clone());
                w.open_setup(&setup, None, true);
                w.window.set_title(Some(&format!("Editing '{name}' — right-click a pane to edit it or save the layout")));
                w.present();
            }
            Err(e) => show_errors(&self.dialog, &[e]),
        }
    }

    fn new_setup(self: &Rc<Self>) {
        let Some(win) = self.win.upgrade() else { return };
        let Some(app) = win.window.application() else { return };
        self.dialog.close();
        let w = Win::new(&app, win.cfg.clone());
        w.new_tab(None);
        w.window.set_title(Some("New setup — split panes, right-click to edit them, then \"Save layout as setup…\""));
        w.present();
    }

    fn rename(self: &Rc<Self>) {
        let Some(old) = self.selected() else { return };
        let me = self.clone();
        let initial = old.clone();
        ask_text(&self.dialog, &format!("Rename '{old}'"), &initial, move |new| {
            if new == old {
                return true;
            }
            match config::rename_setup(&old, &new) {
                Ok(()) => {
                    me.fill();
                    true
                }
                Err(e) => {
                    show_errors(&me.dialog, &[e]);
                    false
                }
            }
        });
    }

    fn delete(self: &Rc<Self>) {
        let Some(name) = self.selected() else { return };
        let me = self.clone();
        confirm(&self.dialog, &format!("Delete setup '{name}'?"), "Delete", move || {
            match config::delete_setup(&name) {
                Ok(()) => me.fill(),
                Err(e) => show_errors(&me.dialog, &[e]),
            }
        });
        self.search.grab_focus();
    }
}
