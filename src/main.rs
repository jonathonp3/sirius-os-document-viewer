mod pdf;
mod settings;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4 as gtk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::settings::Settings;

const PAGE_MARGIN: f64 = 18.0;
const PAGE_GAP: f64 = 12.0;

struct PageView {
    picture: gtk::Picture,
    rendered: Cell<bool>,
    pending: Cell<bool>,
}

struct Document {
    path: PathBuf,
    key: String,
    page_count: usize,
    aspect: f64,
    pages: Vec<PageView>,
    page_texts: Vec<String>,
    temp_dir: PathBuf,
    target_width: Cell<u32>,
    current_page: Cell<usize>,
    generation: u64,
    search_query: RefCell<String>,
    search_page: Cell<usize>,
}

impl Document {
    fn page_height(&self) -> i32 {
        ((self.target_width.get() as f64) * self.aspect)
            .round()
            .max(120.0) as i32
    }

    fn page_top(&self, page: usize) -> f64 {
        PAGE_MARGIN + page as f64 * (self.page_height() as f64 + PAGE_GAP)
    }
}

struct Viewer {
    window: adw::ApplicationWindow,
    title: gtk::Label,
    scrolled: gtk::ScrolledWindow,
    pages_box: gtk::Box,
    page_entry: gtk::Entry,
    page_total: gtk::Label,
    status: gtk::Label,
    search_revealer: gtk::Revealer,
    search_entry: gtk::SearchEntry,
    document: RefCell<Option<Document>>,
    settings: RefCell<Settings>,
    generation: Cell<u64>,
    printing: Cell<bool>,
}

fn main() -> glib::ExitCode {
    if std::env::args().any(|argument| argument == "--version") {
        println!("columba {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }

    let application = adw::Application::builder()
        .application_id("org.siriusos.Columba")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_activate(build_ui);
    application.run_with_args(&["columba"])
}

fn build_ui(application: &adw::Application) {
    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title("Columba")
        .default_width(1100)
        .default_height(800)
        .build();

    let header = adw::HeaderBar::new();
    let title = gtk::Label::new(Some("Columba"));
    title.add_css_class("title");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(42);
    header.set_title_widget(Some(&title));

    let open_button = gtk::Button::from_icon_name("document-open-symbolic");
    open_button.set_tooltip_text(Some("Open PDF (Ctrl+O)"));
    let print_button = gtk::Button::from_icon_name("document-print-symbolic");
    print_button.set_tooltip_text(Some("Print (Ctrl+P)"));
    let previous_button = gtk::Button::from_icon_name("go-previous-symbolic");
    previous_button.set_tooltip_text(Some("Previous page (Page Up)"));
    let next_button = gtk::Button::from_icon_name("go-next-symbolic");
    next_button.set_tooltip_text(Some("Next page (Page Down)"));
    let page_entry = gtk::Entry::new();
    page_entry.set_width_chars(4);
    page_entry.set_max_width_chars(5);
    gtk::prelude::EditableExt::set_alignment(&page_entry, 0.5);
    page_entry.set_tooltip_text(Some("Go to page"));
    let page_total = gtk::Label::new(Some("/ 0"));
    page_total.add_css_class("dim-label");
    let zoom_out_button = gtk::Button::from_icon_name("zoom-out-symbolic");
    zoom_out_button.set_tooltip_text(Some("Zoom out (Ctrl+-)"));
    let zoom_in_button = gtk::Button::from_icon_name("zoom-in-symbolic");
    zoom_in_button.set_tooltip_text(Some("Zoom in (Ctrl+=)"));
    let fit_button = gtk::Button::from_icon_name("zoom-fit-best-symbolic");
    fit_button.set_tooltip_text(Some("Fit width (Ctrl+0)"));
    let search_button = gtk::Button::from_icon_name("edit-find-symbolic");
    search_button.set_tooltip_text(Some("Search document (Ctrl+F)"));
    let fullscreen_button = gtk::Button::from_icon_name("view-fullscreen-symbolic");
    fullscreen_button.set_tooltip_text(Some("Fullscreen (F11)"));

    header.pack_start(&open_button);
    header.pack_start(&print_button);
    header.pack_start(&previous_button);
    header.pack_start(&next_button);
    header.pack_start(&page_entry);
    header.pack_start(&page_total);
    header.pack_end(&fullscreen_button);
    header.pack_end(&search_button);
    header.pack_end(&fit_button);
    header.pack_end(&zoom_in_button);
    header.pack_end(&zoom_out_button);

    let search_entry = gtk::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Find in document"));
    search_entry.set_hexpand(true);
    let search_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    search_box.set_margin_top(6);
    search_box.set_margin_bottom(6);
    search_box.set_margin_start(8);
    search_box.set_margin_end(8);
    search_box.append(&search_entry);
    let search_revealer = gtk::Revealer::new();
    search_revealer.set_transition_type(gtk::RevealerTransitionType::SlideDown);
    search_revealer.set_reveal_child(false);
    search_revealer.set_child(Some(&search_box));

    let pages_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    pages_box.set_margin_top(18);
    pages_box.set_margin_bottom(18);
    pages_box.set_halign(gtk::Align::Fill);
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    scrolled.set_child(Some(&pages_box));

    let status = gtk::Label::new(Some("Open a PDF to begin"));
    status.set_xalign(0.0);
    status.set_margin_top(4);
    status.set_margin_bottom(6);
    status.set_margin_start(12);
    status.set_margin_end(12);
    status.add_css_class("dim-label");

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&search_revealer);
    content.append(&scrolled);
    content.append(&status);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    window.set_content(Some(&toolbar));

    let css = gtk::CssProvider::new();
    css.load_from_string("scrolledwindow.columba-viewer { background-color: @window_bg_color; }\n");
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    scrolled.add_css_class("columba-viewer");

    let viewer = Rc::new(Viewer {
        window: window.clone(),
        title,
        scrolled,
        pages_box,
        page_entry: page_entry.clone(),
        page_total,
        status,
        search_revealer: search_revealer.clone(),
        search_entry: search_entry.clone(),
        document: RefCell::new(None),
        settings: RefCell::new(Settings::load()),
        generation: Cell::new(0),
        printing: Cell::new(false),
    });

    let weak = Rc::downgrade(&viewer);
    open_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.open_dialog();
        }
    });
    let weak = Rc::downgrade(&viewer);
    print_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.print_current();
        }
    });
    let weak = Rc::downgrade(&viewer);
    previous_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.previous_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    next_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.next_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    page_entry.connect_activate(move |entry| {
        if let Some(viewer) = weak.upgrade()
            && let Ok(page) = entry.text().trim().parse::<usize>()
        {
            viewer.goto_page(page.saturating_sub(1));
        }
    });
    let weak = Rc::downgrade(&viewer);
    zoom_in_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.zoom_by(1.15);
        }
    });
    let weak = Rc::downgrade(&viewer);
    zoom_out_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.zoom_by(1.0 / 1.15);
        }
    });
    let weak = Rc::downgrade(&viewer);
    fit_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.fit_width();
        }
    });
    let weak = Rc::downgrade(&viewer);
    search_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.show_search();
        }
    });
    let weak = Rc::downgrade(&viewer);
    fullscreen_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.toggle_fullscreen();
        }
    });
    let weak = Rc::downgrade(&viewer);
    search_entry.connect_search_changed(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.reset_search();
        }
    });
    let weak = Rc::downgrade(&viewer);
    search_entry.connect_activate(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.find_next();
        }
    });

    let weak = Rc::downgrade(&viewer);
    viewer
        .scrolled
        .vadjustment()
        .connect_value_changed(move |adjustment| {
            if let Some(viewer) = weak.upgrade() {
                viewer.on_scroll(adjustment.value(), adjustment.page_size());
            }
        });

    let key_controller = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(&viewer);
    key_controller.connect_key_pressed(move |_, key, _, modifiers| {
        let control = modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK);
        let Some(viewer) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key {
            gtk::gdk::Key::Escape => {
                if viewer.window.is_fullscreen() {
                    viewer.window.unfullscreen();
                } else if viewer.search_revealer.reveals_child() {
                    viewer.search_revealer.set_reveal_child(false);
                }
                glib::Propagation::Stop
            }
            gtk::gdk::Key::F11 => {
                viewer.toggle_fullscreen();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::Page_Down => {
                viewer.next_page();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::Page_Up => {
                viewer.previous_page();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::Home if !control => {
                viewer.goto_page(0);
                glib::Propagation::Stop
            }
            gtk::gdk::Key::End if !control => {
                viewer.goto_last_page();
                glib::Propagation::Stop
            }
            _ if !control => glib::Propagation::Proceed,
            gtk::gdk::Key::o | gtk::gdk::Key::O => {
                viewer.open_dialog();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::f | gtk::gdk::Key::F => {
                viewer.show_search();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::p | gtk::gdk::Key::P => {
                viewer.print_current();
                glib::Propagation::Stop
            }
            gtk::gdk::Key::plus | gtk::gdk::Key::equal | gtk::gdk::Key::KP_Add => {
                viewer.zoom_by(1.15);
                glib::Propagation::Stop
            }
            gtk::gdk::Key::minus | gtk::gdk::Key::KP_Subtract => {
                viewer.zoom_by(1.0 / 1.15);
                glib::Propagation::Stop
            }
            gtk::gdk::Key::_0 | gtk::gdk::Key::KP_0 => {
                viewer.fit_width();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    window.add_controller(key_controller);

    let drop_target = gtk::DropTarget::new(
        gtk::gdk::FileList::static_type(),
        gtk::gdk::DragAction::COPY,
    );
    let weak = Rc::downgrade(&viewer);
    drop_target.connect_drop(move |_, value, _, _| {
        let Ok(files) = value.get::<gtk::gdk::FileList>() else {
            return false;
        };
        let Some(file) = files.files().into_iter().find(|file| file.path().is_some()) else {
            return false;
        };
        let Some(path) = file.path() else {
            return false;
        };
        let Some(viewer) = weak.upgrade() else {
            return false;
        };
        viewer.open_pdf(path);
        true
    });
    window.add_controller(drop_target);

    let weak = Rc::downgrade(&viewer);
    window.connect_close_request(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.save_position();
            viewer.cleanup_render_cache();
        }
        glib::Propagation::Proceed
    });

    if let Some(path) = initial_path() {
        viewer.open_pdf(path);
    }
    window.present();
    let weak = Rc::downgrade(&viewer);
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        if let Some(viewer) = weak.upgrade()
            && viewer.document.borrow().is_some()
            && viewer.scrolled.width() > 200
        {
            viewer.fit_width();
        }
    });
}

fn initial_path() -> Option<PathBuf> {
    let argument = std::env::args().skip(1).find(|arg| !arg.starts_with('-'))?;
    if argument.contains("://") {
        gio::File::for_uri(&argument).path()
    } else {
        Some(PathBuf::from(argument))
    }
}

impl Viewer {
    fn title_for(&self, path: &Path) -> String {
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Columba".to_string())
    }

    fn page_target_width(&self) -> u32 {
        let width = self.scrolled.width();
        if width > 300 {
            (width - 48).max(320) as u32
        } else {
            900
        }
    }

    fn open_dialog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Open PDF");
        dialog.set_modal(true);
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("PDF documents"));
        filter.add_suffix("pdf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            if let Ok(file) = dialog.open_future(Some(&window)).await
                && let Some(path) = file.path()
                && let Some(viewer) = weak.upgrade()
            {
                viewer.open_pdf(path);
            }
        });
    }

    fn open_pdf(self: &Rc<Self>, path: PathBuf) {
        self.save_position();
        let info = match pdf::inspect(&path) {
            Ok(info) => info,
            Err(error) => {
                self.status
                    .set_text(&format!("Could not open PDF: {error}"));
                return;
            }
        };
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let temp_dir =
            glib::user_cache_dir().join(format!("columba-{}-{timestamp}", std::process::id()));
        if let Err(error) = std::fs::create_dir_all(&temp_dir) {
            self.status
                .set_text(&format!("Could not create render cache: {error}"));
            return;
        }
        let page_texts = pdf::extract_page_texts(&path);
        let target_width = self.page_target_width();
        let page_height = ((target_width as f64) * info.aspect).round().max(120.0) as i32;
        let mut pages = Vec::with_capacity(info.pages);
        for _ in 0..info.pages {
            let picture = gtk::Picture::new();
            picture.set_can_shrink(true);
            picture.set_content_fit(gtk::ContentFit::Contain);
            picture.set_size_request(target_width as i32, page_height);
            picture.set_halign(gtk::Align::Center);
            picture.add_css_class("page");
            pages.push(PageView {
                picture,
                rendered: Cell::new(false),
                pending: Cell::new(false),
            });
        }

        let old = self.document.borrow_mut().take();
        if let Some(old) = old {
            let _ = std::fs::remove_dir_all(&old.temp_dir);
        }
        while let Some(child) = self.pages_box.first_child() {
            self.pages_box.remove(&child);
        }
        for page in &pages {
            self.pages_box.append(&page.picture);
        }

        let key = path.to_string_lossy().to_string();
        let start_page = self
            .settings
            .borrow()
            .page_positions
            .get(&key)
            .copied()
            .unwrap_or(0)
            .min(info.pages.saturating_sub(1));
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        *self.document.borrow_mut() = Some(Document {
            path: path.clone(),
            key,
            page_count: info.pages,
            aspect: info.aspect,
            pages,
            page_texts,
            temp_dir,
            target_width: Cell::new(target_width),
            current_page: Cell::new(start_page),
            generation,
            search_query: RefCell::new(String::new()),
            search_page: Cell::new(0),
        });
        let title = self.title_for(&path);
        self.title.set_text(&title);
        self.window.set_title(Some(&format!("{title} — Columba")));
        self.page_total.set_text(&format!("/ {}", info.pages));
        self.page_entry.set_text(&(start_page + 1).to_string());
        self.status
            .set_text(&format!("{} pages · {}", info.pages, path.display()));
        self.scrolled.vadjustment().set_value(0.0);
        self.goto_page(start_page);
        self.update_visible_pages();
    }

    fn save_position(&self) {
        let (key, page) = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            let page = self.current_page_for_scroll();
            let page = page
                .unwrap_or(document.current_page.get())
                .min(document.page_count.saturating_sub(1));
            (document.key.clone(), page)
        };
        self.settings.borrow_mut().page_positions.insert(key, page);
        self.settings.borrow().save();
    }

    fn cleanup_render_cache(&self) {
        if let Some(document) = self.document.borrow_mut().take() {
            let _ = std::fs::remove_dir_all(&document.temp_dir);
        }
    }

    fn current_page_for_scroll(&self) -> Option<usize> {
        let document = self.document.borrow();
        let document = document.as_ref()?;
        let adjustment = self.scrolled.vadjustment();
        let center = adjustment.value() + adjustment.page_size() * 0.5;
        let stride = document.page_height() as f64 + PAGE_GAP;
        let page = ((center - PAGE_MARGIN) / stride).floor() as isize;
        Some(page.clamp(0, document.page_count as isize - 1) as usize)
    }

    fn on_scroll(self: &Rc<Self>, value: f64, page_size: f64) {
        let Some(page) = self.current_page_for_scroll() else {
            return;
        };
        let changed = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            document.current_page.get() != page
        };
        if changed {
            if let Some(document) = self.document.borrow().as_ref() {
                document.current_page.set(page);
            }
            self.page_entry.set_text(&(page + 1).to_string());
            self.save_position();
        }
        self.update_visible_pages();
        let _ = (value, page_size);
    }

    fn update_visible_pages(self: &Rc<Self>) {
        let adjustment = self.scrolled.vadjustment();
        let value = adjustment.value();
        let visible = if adjustment.page_size() > 0.0 {
            adjustment.page_size()
        } else {
            self.scrolled.height() as f64
        };
        let (start, end, generation) = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            let stride = document.page_height() as f64 + PAGE_GAP;
            let start = (((value - 400.0 - PAGE_MARGIN) / stride).floor()).max(0.0) as usize;
            let end = (((value + visible + 400.0 - PAGE_MARGIN) / stride).ceil())
                .clamp(0.0, document.page_count as f64 - 1.0) as usize;
            (start, end, document.generation)
        };
        for index in start..=end {
            let should_render = {
                let document = self.document.borrow();
                let Some(document) = document.as_ref() else {
                    return;
                };
                let Some(page) = document.pages.get(index) else {
                    continue;
                };
                !page.rendered.get() && !page.pending.get()
            };
            if should_render {
                self.request_page_render(index, generation);
            }
        }
    }

    fn request_page_render(self: &Rc<Self>, index: usize, generation: u64) {
        let (path, directory) = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            if document.generation != generation {
                return;
            }
            let Some(page) = document.pages.get(index) else {
                return;
            };
            if page.pending.get() || page.rendered.get() {
                return;
            }
            page.pending.set(true);
            (document.path.clone(), document.temp_dir.clone())
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(pdf::render_page(&path, index + 1, &directory));
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(60), move || {
            match receiver.try_recv() {
                Ok(result) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.finish_page_render(index, generation, result);
                    }
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.finish_page_render(
                            index,
                            generation,
                            Err("Page renderer stopped unexpectedly".to_string()),
                        );
                    }
                    glib::ControlFlow::Break
                }
            }
        });
    }

    fn finish_page_render(
        self: &Rc<Self>,
        index: usize,
        generation: u64,
        result: Result<PathBuf, String>,
    ) {
        let (picture, page_height, width) = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            if document.generation != generation {
                return;
            }
            let Some(page) = document.pages.get(index) else {
                return;
            };
            page.pending.set(false);
            (
                page.picture.clone(),
                document.page_height(),
                document.target_width.get(),
            )
        };
        match result {
            Ok(path) => match gtk::gdk::Texture::from_filename(&path) {
                Ok(texture) => {
                    picture.set_paintable(Some(&texture));
                    if let Some(document) = self.document.borrow().as_ref()
                        && let Some(page) = document.pages.get(index)
                    {
                        page.rendered.set(true);
                    }
                }
                Err(error) => {
                    self.status
                        .set_text(&format!("Could not display page {}: {error}", index + 1));
                }
            },
            Err(error) => {
                self.status
                    .set_text(&format!("Could not render page {}: {error}", index + 1));
            }
        }
        let _ = (picture, page_height, width);
    }

    fn goto_page(self: &Rc<Self>, page: usize) {
        let (page, page_count, page_top, page_height, width) = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            let page = page.min(document.page_count - 1);
            (
                page,
                document.page_count,
                document.page_top(page),
                document.page_height(),
                document.target_width.get(),
            )
        };
        let _ = (page_count, page_height, width);
        self.scrolled.vadjustment().set_value(page_top);
        self.page_entry.set_text(&(page + 1).to_string());
        if let Some(document) = self.document.borrow().as_ref() {
            document.current_page.set(page);
        }
    }

    fn goto_last_page(self: &Rc<Self>) {
        let count = self
            .document
            .borrow()
            .as_ref()
            .map(|document| document.page_count);
        if let Some(count) = count {
            self.goto_page(count - 1);
        }
    }

    fn previous_page(self: &Rc<Self>) {
        let page = self
            .document
            .borrow()
            .as_ref()
            .map(|document| document.current_page.get());
        if let Some(page) = page {
            self.goto_page(page.saturating_sub(1));
        }
    }

    fn next_page(self: &Rc<Self>) {
        let (page, count) = self
            .document
            .borrow()
            .as_ref()
            .map(|document| (document.current_page.get(), document.page_count))
            .unwrap_or((0, 0));
        if count > 0 {
            self.goto_page((page + 1).min(count - 1));
        }
    }

    fn zoom_by(self: &Rc<Self>, factor: f64) {
        let current = self
            .document
            .borrow()
            .as_ref()
            .map(|document| document.target_width.get());
        let Some(current) = current else {
            return;
        };
        let width = ((current as f64) * factor).round().clamp(320.0, 3200.0) as u32;
        self.set_target_width(width);
    }

    fn fit_width(self: &Rc<Self>) {
        self.set_target_width(self.page_target_width());
    }

    fn set_target_width(self: &Rc<Self>, width: u32) {
        let current_page = self.current_page_for_scroll().unwrap_or(0);
        let page_height = {
            let mut document = self.document.borrow_mut();
            let Some(document) = document.as_mut() else {
                return;
            };
            document.target_width.set(width);
            let page_height = document.page_height();
            for page in &document.pages {
                page.picture.set_size_request(width as i32, page_height);
            }
            page_height
        };
        let _ = page_height;
        self.goto_page(current_page);
        self.update_visible_pages();
    }

    fn reset_search(&self) {
        if let Some(document) = self.document.borrow().as_ref() {
            document.search_query.borrow_mut().clear();
            document.search_page.set(0);
        }
    }

    fn show_search(self: &Rc<Self>) {
        self.search_revealer.set_reveal_child(true);
        self.search_entry.grab_focus();
    }

    fn find_next(self: &Rc<Self>) {
        let query = self.search_entry.text().trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let found = {
            let document = self.document.borrow();
            let Some(document) = document.as_ref() else {
                return;
            };
            let same_query = document.search_query.borrow().as_str() == query;
            let start = if same_query {
                (document.search_page.get() + 1) % document.page_count
            } else {
                document.current_page.get()
            };
            (0..document.page_count)
                .map(|offset| (start + offset) % document.page_count)
                .find(|page| {
                    document
                        .page_texts
                        .get(*page)
                        .is_some_and(|text| text.to_lowercase().contains(&query))
                })
                .map(|page| (page, same_query))
        };
        if let Some((page, same_query)) = found {
            if let Some(document) = self.document.borrow().as_ref() {
                if !same_query {
                    document.search_query.replace(query);
                }
                document.search_page.set(page);
            }
            self.goto_page(page);
            self.status.set_text(&format!("Match on page {}", page + 1));
        } else {
            self.status.set_text("No matches in this document");
        }
    }

    fn print_current(self: &Rc<Self>) {
        if self.printing.get() {
            return;
        }
        let Some((path, page_count)) = self
            .document
            .borrow()
            .as_ref()
            .map(|document| (document.path.clone(), document.page_count))
        else {
            self.status.set_text("No PDF open to print");
            return;
        };
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = glib::user_cache_dir()
            .join(format!("columba-print-{}-{timestamp}", std::process::id()));
        if let Err(error) = std::fs::create_dir_all(&directory) {
            self.status
                .set_text(&format!("Could not prepare print cache: {error}"));
            return;
        }
        self.printing.set(true);
        self.status.set_text("Preparing pages for printing…");
        let (sender, receiver) = mpsc::channel();
        let worker_directory = directory.clone();
        std::thread::spawn(move || {
            for page in 1..=page_count {
                if let Err(error) = pdf::render_page(&path, page, &worker_directory) {
                    let _ = sender.send(Err(error));
                    return;
                }
            }
            let _ = sender.send(Ok(()));
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(100), move || {
            match receiver.try_recv() {
                Ok(Ok(())) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.open_print_dialog(directory.clone(), page_count);
                    }
                    glib::ControlFlow::Break
                }
                Ok(Err(error)) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.printing.set(false);
                        viewer
                            .status
                            .set_text(&format!("Could not prepare print pages: {error}"));
                    }
                    let _ = std::fs::remove_dir_all(&directory);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.printing.set(false);
                        viewer
                            .status
                            .set_text("Print preparation stopped unexpectedly");
                    }
                    let _ = std::fs::remove_dir_all(&directory);
                    glib::ControlFlow::Break
                }
            }
        });
    }

    fn open_print_dialog(self: &Rc<Self>, directory: PathBuf, page_count: usize) {
        let operation = gtk::PrintOperation::new();
        operation.set_unit(gtk::Unit::Points);
        operation.set_n_pages(page_count as i32);
        operation.set_embed_page_setup(true);
        let draw_directory = directory.clone();
        operation.connect_draw_page(move |_, context, page_nr| {
            let page_path = draw_directory.join(format!("page-{}.png", page_nr + 1));
            let Ok(image) = image::open(&page_path) else {
                return;
            };
            let rgb = image.to_rgb8();
            let width = rgb.width() as i32;
            let height = rgb.height() as i32;
            let Some(stride) = gtk::cairo::Format::Rgb24
                .stride_for_width(width as u32)
                .ok()
            else {
                return;
            };
            let mut data = vec![0u8; stride as usize * height as usize];
            for (y, row) in rgb.rows().enumerate() {
                let offset = y * stride as usize;
                for (x, pixel) in row.enumerate() {
                    let index = offset + x * 4;
                    data[index] = pixel[2];
                    data[index + 1] = pixel[1];
                    data[index + 2] = pixel[0];
                }
            }
            let Ok(surface) = gtk::cairo::ImageSurface::create_for_data(
                data,
                gtk::cairo::Format::Rgb24,
                width,
                height,
                stride,
            ) else {
                return;
            };
            let cr = context.cairo_context();
            let page_width = context.width();
            let page_height = context.height();
            let margin = 36.0;
            let available_width = (page_width - margin * 2.0).max(1.0);
            let available_height = (page_height - margin * 2.0).max(1.0);
            let scale =
                (available_width / f64::from(width)).min(available_height / f64::from(height));
            let draw_width = f64::from(width) * scale;
            let draw_height = f64::from(height) * scale;
            let x = (page_width - draw_width) / 2.0;
            let y = (page_height - draw_height) / 2.0;
            let _ = cr.save();
            cr.translate(x, y);
            cr.scale(scale, scale);
            if cr.set_source_surface(&surface, 0.0, 0.0).is_ok() {
                let _ = cr.paint();
            }
            let _ = cr.restore();
        });
        let result = operation.run(gtk::PrintOperationAction::PrintDialog, Some(&self.window));
        self.printing.set(false);
        let _ = std::fs::remove_dir_all(&directory);
        match result {
            Ok(gtk::PrintOperationResult::Error) => {
                let message = operation
                    .error()
                    .map(|error| error.to_string())
                    .unwrap_or_else(|| "Unknown print error".to_string());
                self.status.set_text(&format!("Print failed: {message}"));
            }
            Ok(gtk::PrintOperationResult::Apply) => {
                self.status.set_text("Printed document");
            }
            Ok(_) => {
                self.status.set_text("Print cancelled");
            }
            Err(error) => {
                self.status.set_text(&format!("Print failed: {error}"));
            }
        }
    }

    fn toggle_fullscreen(self: &Rc<Self>) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }
}
