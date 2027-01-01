mod agent;
mod documents;
mod ocr;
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
    overlay: gtk::Overlay,
    picture: gtk::Picture,
    thumbnail: gtk::Picture,
    selection: Rc<PageSelection>,
    rendered: Cell<bool>,
    pending: Cell<bool>,
}

struct PageSelection {
    area: gtk::DrawingArea,
    words: Rc<Vec<pdf::TextWord>>,
    page_width: f64,
    page_height: f64,
    ink_mode: Rc<Cell<bool>>,
    ink_path: RefCell<Vec<(f64, f64)>>,
    ink_finished: Rc<dyn Fn(Vec<[f64; 2]>)>,
    note_mode: Rc<Cell<bool>>,
    note_finished: Rc<dyn Fn([f64; 4])>,
    notes: Rc<RefCell<Vec<pdf::NoteAnnotation>>>,
    note_opened: Rc<dyn Fn(String)>,
    text_box_mode: Rc<Cell<bool>>,
    text_box_finished: Rc<dyn Fn([f64; 4])>,
    signature_mode: Rc<Cell<bool>>,
    signature_finished: Rc<dyn Fn([f64; 4])>,
    stamp_mode: Rc<Cell<bool>>,
    stamp_finished: Rc<dyn Fn([f64; 4])>,
    anchor: Cell<Option<usize>>,
    focus: Cell<Option<usize>>,
    drag_start: Cell<(f64, f64)>,
}

impl PageSelection {
    fn word_at(&self, x: f64, y: f64) -> Option<usize> {
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let page_x = x * self.page_width / width;
        let page_y = y * self.page_height / height;
        let mut best: Option<(usize, f64)> = None;
        for (index, word) in self.words.iter().enumerate() {
            let dx = if page_x < word.x_min {
                word.x_min - page_x
            } else if page_x > word.x_max {
                page_x - word.x_max
            } else {
                0.0
            };
            let dy = if page_y < word.y_min {
                word.y_min - page_y
            } else if page_y > word.y_max {
                page_y - word.y_max
            } else {
                0.0
            };
            let distance = dx * dx + dy * dy;
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((index, distance));
            }
        }
        best.map(|(index, _)| index)
    }

    fn selected_range(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.get()?;
        let focus = self.focus.get()?;
        Some((anchor.min(focus), anchor.max(focus)))
    }

    fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selected_range()?;
        let mut result = String::new();
        let mut last_line = None;
        for word in self.words.iter().skip(start).take(end - start + 1) {
            if let Some(line) = last_line {
                if line == word.line {
                    result.push(' ');
                } else {
                    result.push('\n');
                }
            }
            result.push_str(&word.text);
            last_line = Some(word.line);
        }
        (!result.is_empty()).then_some(result)
    }

    fn selected_quads(&self) -> Option<Vec<[f64; 8]>> {
        let (start, end) = self.selected_range()?;
        let quads: Vec<[f64; 8]> = self
            .words
            .iter()
            .skip(start)
            .take(end - start + 1)
            .map(|word| {
                let top = self.page_height - word.y_min;
                let bottom = self.page_height - word.y_max;
                [
                    word.x_min, top, word.x_max, top, word.x_min, bottom, word.x_max, bottom,
                ]
            })
            .collect();
        (!quads.is_empty()).then_some(quads)
    }

    fn clear_selection(&self) {
        self.anchor.set(None);
        self.focus.set(None);
        self.area.queue_draw();
    }

    fn ink_points(&self) -> Option<Vec<[f64; 2]>> {
        let path = self.ink_path.borrow();
        if path.len() < 2 {
            return None;
        }
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        Some(
            path.iter()
                .map(|(x, y)| {
                    [
                        x * self.page_width / width,
                        self.page_height - y * self.page_height / height,
                    ]
                })
                .collect(),
        )
    }

    fn clear_ink(&self) {
        self.ink_path.borrow_mut().clear();
        self.area.queue_draw();
    }

    fn finish_ink(&self) {
        let points = self.ink_points();
        self.clear_ink();
        if let Some(points) = points {
            (self.ink_finished)(points);
        }
    }

    fn note_rect_at(&self, x: f64, y: f64) -> [f64; 4] {
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return [0.0, 0.0, 24.0, 24.0];
        }
        let page_x = (x * self.page_width / width).clamp(0.0, (self.page_width - 24.0).max(0.0));
        let page_y = self.page_height - y * self.page_height / height;
        let bottom = (page_y - 24.0).clamp(0.0, (self.page_height - 24.0).max(0.0));
        [page_x, bottom, page_x + 24.0, bottom + 24.0]
    }

    fn text_box_rect_at(&self, x: f64, y: f64) -> [f64; 4] {
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return [0.0, 0.0, 220.0, 100.0];
        }
        let box_width = 220.0_f64.min(self.page_width);
        let box_height = 100.0_f64.min(self.page_height);
        let page_x = (x * self.page_width / width).clamp(0.0, self.page_width - box_width);
        let page_y = self.page_height - y * self.page_height / height;
        let bottom = (page_y - box_height).clamp(0.0, self.page_height - box_height);
        [page_x, bottom, page_x + box_width, bottom + box_height]
    }

    fn annotation_rect_at(&self, x: f64, y: f64, box_width: f64, box_height: f64) -> [f64; 4] {
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return [0.0, 0.0, box_width, box_height];
        }
        let box_width = box_width.min(self.page_width);
        let box_height = box_height.min(self.page_height);
        let page_x = (x * self.page_width / width).clamp(0.0, self.page_width - box_width);
        let page_y = self.page_height - y * self.page_height / height;
        let bottom = (page_y - box_height).clamp(0.0, self.page_height - box_height);
        [page_x, bottom, page_x + box_width, bottom + box_height]
    }

    fn note_at(&self, x: f64, y: f64) -> Option<String> {
        let width = f64::from(self.area.width());
        let height = f64::from(self.area.height());
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let page_x = x * self.page_width / width;
        let page_y = self.page_height - y * self.page_height / height;
        self.notes
            .borrow()
            .iter()
            .find(|note| {
                page_x >= note.rect[0]
                    && page_x <= note.rect[2]
                    && page_y >= note.rect[1]
                    && page_y <= note.rect[3]
            })
            .map(|note| note.contents.clone())
    }

    fn add_note(&self, rect: [f64; 4], contents: String) {
        self.notes
            .borrow_mut()
            .push(pdf::NoteAnnotation { rect, contents });
    }

    fn draw(&self, cr: &gtk::cairo::Context, width: i32, height: i32) {
        let scale_x = f64::from(width) / self.page_width;
        let scale_y = f64::from(height) / self.page_height;
        if let Some((start, end)) = self.selected_range() {
            let _ = cr.save();
            cr.set_source_rgba(0.24, 0.52, 0.95, 0.32);
            for word in self.words.iter().skip(start).take(end - start + 1) {
                cr.rectangle(
                    word.x_min * scale_x,
                    word.y_min * scale_y,
                    (word.x_max - word.x_min) * scale_x,
                    (word.y_max - word.y_min) * scale_y,
                );
                let _ = cr.fill();
            }
            let _ = cr.restore();
        }
        let ink = self.ink_path.borrow();
        if !ink.is_empty() {
            let _ = cr.save();
            cr.set_source_rgba(0.537, 0.706, 0.98, 0.85);
            cr.set_line_width(2.0);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.set_line_join(gtk::cairo::LineJoin::Round);
            let mut points = ink.iter();
            if let Some(&(x, y)) = points.next() {
                cr.move_to(x, y);
                for &(x, y) in points {
                    cr.line_to(x, y);
                }
                let _ = cr.stroke();
            }
            let _ = cr.restore();
        }
    }
}

enum FormControl {
    Text(gtk::Entry),
    Check(gtk::CheckButton),
    Choice(gtk::DropDown, Vec<String>),
}

struct Document {
    id: u64,
    path: PathBuf,
    source_path: PathBuf,
    key: String,
    title: String,
    page_count: usize,
    aspect: f64,
    pages: Vec<PageView>,
    page_texts: Vec<String>,
    page_sizes: Vec<(f64, f64)>,
    temp_dir: PathBuf,
    target_width: Cell<u32>,
    current_page: Cell<usize>,
    generation: u64,
    search_query: RefCell<String>,
    search_page: Cell<usize>,
    outline: Vec<pdf::OutlineEntry>,
    thumbnails_started: Cell<bool>,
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
    ink_toggle: gtk::ToggleButton,
    ink_mode: Rc<Cell<bool>>,
    note_mode: Rc<Cell<bool>>,
    text_box_mode: Rc<Cell<bool>>,
    signature_mode: Rc<Cell<bool>>,
    stamp_mode: Rc<Cell<bool>>,
    sidebar_revealer: gtk::Revealer,
    sidebar_toggle: gtk::ToggleButton,
    thumbnails_list: gtk::ListBox,
    outline_list: gtk::ListBox,
    tab_bar: gtk::Box,
    documents: RefCell<Vec<Document>>,
    active_tab: Cell<usize>,
    next_document_id: Cell<u64>,
    settings: RefCell<Settings>,
    generation: Cell<u64>,
    printing: Cell<bool>,
    ocr_running: Cell<bool>,
}

thread_local! {
    static CURRENT_VIEWER: RefCell<Option<Rc<Viewer>>> = const { RefCell::new(None) };
    static THEME_OVERLAY_PROVIDER: RefCell<Option<gtk::CssProvider>> =
        const { RefCell::new(None) };
    static THEME_MATCHING_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

struct BundledTheme {
    name: &'static str,
    light: Option<&'static str>,
    dark: &'static str,
}

const BUNDLED_THEMES: &[BundledTheme] = &[
    BundledTheme {
        name: "Sweet",
        light: Some(include_str!("../themes/libadwaita/Sweet/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar-Blue/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-mars",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-mars/dark.css"),
    },
    BundledTheme {
        name: "Space-dark",
        light: Some(include_str!("../themes/libadwaita/Space-dark/light.css")),
        dark: include_str!("../themes/libadwaita/Space-dark/dark.css"),
    },
];

fn theme_overlay_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        glib::user_data_dir().join("themes"),
        glib::home_dir().join(".themes"),
    ];
    dirs.extend(
        glib::system_data_dirs()
            .into_iter()
            .map(|directory| directory.join("themes")),
    );
    dirs
}

fn safe_theme_name(theme_name: &str) -> bool {
    !theme_name.is_empty()
        && theme_name != "."
        && theme_name != ".."
        && !theme_name.contains('/')
}

fn find_theme_directory_overlay_in(
    theme_dirs: &[PathBuf],
    theme_name: &str,
    dark: bool,
) -> Option<PathBuf> {
    if !safe_theme_name(theme_name) {
        return None;
    }
    let preferred = if dark { "dark.css" } else { "light.css" };
    let fallback = if dark { "light.css" } else { "dark.css" };
    for theme_root in theme_dirs {
        let overlay_dir = theme_root.join(theme_name).join("libadwaita");
        for filename in [preferred, fallback] {
            let path = overlay_dir.join(filename);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn bundled_theme(theme_name: &str, dark: bool) -> Option<&'static str> {
    let theme = BUNDLED_THEMES
        .iter()
        .find(|theme| theme.name == theme_name)?;
    if dark {
        Some(theme.dark)
    } else if let Some(light) = theme.light {
        Some(light)
    } else {
        Some(theme.dark)
    }
}

fn system_theme_overlay(theme_name: &str, dark: bool) -> Option<String> {
    if let Some(path) =
        find_theme_directory_overlay_in(&theme_overlay_dirs(), theme_name, dark)
    {
        if let Ok(css) = std::fs::read_to_string(path) {
            return Some(css);
        }
    }
    bundled_theme(theme_name, dark).map(str::to_string)
}

fn update_system_theme_overlay(settings: &gio::Settings) {
    let theme_name = settings.string("gtk-theme");
    let css = system_theme_overlay(&theme_name, adw::StyleManager::default().is_dark());
    let Some(display) = gtk::gdk::Display::default() else { return };
    THEME_OVERLAY_PROVIDER.with(|slot| {
        if let Some(previous) = slot.borrow_mut().take() {
            gtk::style_context_remove_provider_for_display(&display, &previous);
        }
        if let Some(css) = css {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&css);
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *slot.borrow_mut() = Some(provider);
        }
    });
}

fn install_system_theme_matching() {
    if THEME_MATCHING_INSTALLED.with(|installed| installed.replace(true)) {
        return;
    }
    let settings = gio::Settings::new("org.gnome.desktop.interface");
    update_system_theme_overlay(&settings);
    let settings_theme = settings.clone();
    settings.connect_changed(Some("gtk-theme"), move |_, _| {
        update_system_theme_overlay(&settings_theme);
    });
    let settings_scheme = settings.clone();
    adw::StyleManager::default().connect_dark_notify(move |_| {
        update_system_theme_overlay(&settings_scheme);
    });
}

fn main() -> glib::ExitCode {
    if std::env::args().skip(1).any(|argument| argument == "--mcp") {
        return agent::run_mcp();
    }
    if std::env::args().any(|argument| argument == "--version") {
        println!("columba {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }

    let application = adw::Application::builder()
        .application_id("org.siriusos.Columba")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application.connect_shutdown(|_| agent::shutdown());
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
    let sidebar_toggle = gtk::ToggleButton::new();
    sidebar_toggle.set_icon_name("view-sidebar-symbolic");
    sidebar_toggle.set_tooltip_text(Some("Show thumbnails and outline (F9)"));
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
    let annotate_button = gtk::MenuButton::new();
    annotate_button.set_icon_name("document-edit-symbolic");
    annotate_button.set_tooltip_text(Some("Annotate selected text"));
    let ink_toggle = gtk::ToggleButton::new();
    ink_toggle.set_icon_name("x-office-drawing-symbolic");
    ink_toggle.set_tooltip_text(Some("Draw freehand ink on the page"));
    let fullscreen_button = gtk::Button::from_icon_name("view-fullscreen-symbolic");
    fullscreen_button.set_tooltip_text(Some("Fullscreen (F11)"));
    let menu_button = gtk::MenuButton::new();
    menu_button.set_icon_name("open-menu-symbolic");
    menu_button.set_tooltip_text(Some("Menu"));

    header.pack_start(&open_button);
    header.pack_start(&sidebar_toggle);
    header.pack_start(&print_button);
    header.pack_start(&previous_button);
    header.pack_start(&next_button);
    header.pack_start(&page_entry);
    header.pack_start(&page_total);
    header.pack_end(&fullscreen_button);
    header.pack_end(&search_button);
    header.pack_end(&annotate_button);
    header.pack_end(&ink_toggle);
    header.pack_end(&fit_button);
    header.pack_end(&zoom_in_button);
    header.pack_end(&zoom_out_button);
    header.pack_end(&menu_button);

    let menu_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu_box.set_margin_top(6);
    menu_box.set_margin_bottom(6);
    menu_box.set_margin_start(6);
    menu_box.set_margin_end(6);
    let settings_button = gtk::Button::with_label("Settings");
    settings_button.add_css_class("flat");
    let about_button = gtk::Button::with_label("About Columba");
    about_button.add_css_class("flat");
    let help_button = gtk::Button::with_label("Help");
    help_button.add_css_class("flat");
    let copy_page_button = gtk::Button::with_label("Copy Page Text");
    copy_page_button.add_css_class("flat");
    let rotate_page_right_button = gtk::Button::with_label("Rotate Page Right");
    rotate_page_right_button.add_css_class("flat");
    let rotate_page_left_button = gtk::Button::with_label("Rotate Page Left");
    rotate_page_left_button.add_css_class("flat");
    let rotate_all_button = gtk::Button::with_label("Rotate All Pages Right");
    rotate_all_button.add_css_class("flat");
    let delete_page_button = gtk::Button::with_label("Delete Current Page");
    delete_page_button.add_css_class("flat");
    let move_page_up_button = gtk::Button::with_label("Move Page Up");
    move_page_up_button.add_css_class("flat");
    let move_page_down_button = gtk::Button::with_label("Move Page Down");
    move_page_down_button.add_css_class("flat");
    let extract_page_button = gtk::Button::with_label("Extract Current Page…");
    extract_page_button.add_css_class("flat");
    let merge_button = gtk::Button::with_label("Merge PDF…");
    merge_button.add_css_class("flat");
    let split_button = gtk::Button::with_label("Split After Current Page…");
    split_button.add_css_class("flat");
    let form_button = gtk::Button::with_label("Fill Form Fields…");
    form_button.add_css_class("flat");
    let ocr_button = gtk::Button::with_label("OCR Current Page");
    ocr_button.add_css_class("flat");
    menu_box.append(&copy_page_button);
    menu_box.append(&rotate_page_right_button);
    menu_box.append(&rotate_page_left_button);
    menu_box.append(&rotate_all_button);
    menu_box.append(&delete_page_button);
    menu_box.append(&move_page_up_button);
    menu_box.append(&move_page_down_button);
    menu_box.append(&extract_page_button);
    menu_box.append(&merge_button);
    menu_box.append(&split_button);
    menu_box.append(&form_button);
    menu_box.append(&ocr_button);
    let recent_button = gtk::Button::with_label("Recent Documents");
    recent_button.add_css_class("flat");
    menu_box.append(&recent_button);
    menu_box.append(&settings_button);
    menu_box.append(&help_button);
    menu_box.append(&about_button);
    let menu_popover = gtk::Popover::new();
    menu_popover.set_child(Some(&menu_box));
    menu_button.set_popover(Some(&menu_popover));

    let annotate_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    annotate_box.set_margin_top(6);
    annotate_box.set_margin_bottom(6);
    annotate_box.set_margin_start(6);
    annotate_box.set_margin_end(6);
    let highlight_button = gtk::Button::with_label("Highlight");
    highlight_button.add_css_class("flat");
    let underline_button = gtk::Button::with_label("Underline");
    underline_button.add_css_class("flat");
    let strikeout_button = gtk::Button::with_label("Strikeout");
    strikeout_button.add_css_class("flat");
    let note_button = gtk::Button::with_label("Sticky Note");
    note_button.add_css_class("flat");
    let text_box_button = gtk::Button::with_label("Text Box");
    text_box_button.add_css_class("flat");
    let signature_button = gtk::Button::with_label("Signature");
    signature_button.add_css_class("flat");
    let stamp_button = gtk::Button::with_label("Stamp");
    stamp_button.add_css_class("flat");
    annotate_box.append(&highlight_button);
    annotate_box.append(&underline_button);
    annotate_box.append(&strikeout_button);
    annotate_box.append(&note_button);
    annotate_box.append(&text_box_button);
    annotate_box.append(&signature_button);
    annotate_box.append(&stamp_button);
    let annotate_popover = gtk::Popover::new();
    annotate_popover.set_child(Some(&annotate_box));
    annotate_button.set_popover(Some(&annotate_popover));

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

    let thumbnails_list = gtk::ListBox::new();
    thumbnails_list.set_selection_mode(gtk::SelectionMode::Single);
    thumbnails_list.set_activate_on_single_click(true);
    thumbnails_list.add_css_class("thumbnail-list");
    let thumbnail_scroll = gtk::ScrolledWindow::new();
    thumbnail_scroll.set_vexpand(true);
    thumbnail_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    thumbnail_scroll.set_child(Some(&thumbnails_list));

    let outline_list = gtk::ListBox::new();
    outline_list.set_selection_mode(gtk::SelectionMode::Single);
    outline_list.set_activate_on_single_click(true);
    outline_list.add_css_class("outline-list");
    let outline_scroll = gtk::ScrolledWindow::new();
    outline_scroll.set_vexpand(true);
    outline_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    outline_scroll.set_child(Some(&outline_list));

    let sidebar_stack = gtk::Stack::new();
    sidebar_stack.add_named(&thumbnail_scroll, Some("pages"));
    sidebar_stack.add_named(&outline_scroll, Some("contents"));
    let sidebar_switcher = gtk::StackSwitcher::new();
    sidebar_switcher.set_stack(Some(&sidebar_stack));
    sidebar_switcher.set_halign(gtk::Align::Center);
    sidebar_switcher.set_margin_top(6);
    sidebar_switcher.set_margin_bottom(6);
    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.set_size_request(200, -1);
    sidebar_box.append(&sidebar_switcher);
    sidebar_box.append(&sidebar_stack);
    let sidebar_revealer = gtk::Revealer::new();
    sidebar_revealer.set_transition_type(gtk::RevealerTransitionType::SlideRight);
    sidebar_revealer.set_reveal_child(false);
    sidebar_revealer.set_child(Some(&sidebar_box));

    let tab_bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    tab_bar.set_margin_top(4);
    tab_bar.set_margin_bottom(4);
    tab_bar.set_margin_start(8);
    tab_bar.set_margin_end(8);
    tab_bar.add_css_class("tab-strip");
    let tab_scroll = gtk::ScrolledWindow::new();
    tab_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    tab_scroll.set_propagate_natural_height(true);
    tab_scroll.set_child(Some(&tab_bar));

    let status = gtk::Label::new(Some("Open a PDF to begin"));
    status.set_xalign(0.0);
    status.set_margin_top(4);
    status.set_margin_bottom(6);
    status.set_margin_start(12);
    status.set_margin_end(12);
    status.add_css_class("dim-label");

    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&search_revealer);
    content.append(&tab_scroll);
    let main_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    main_row.append(&sidebar_revealer);
    main_row.append(&scrolled);
    content.append(&main_row);
    content.append(&status);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    window.set_content(Some(&toolbar));

    install_system_theme_matching();
    let css = gtk::CssProvider::new();
    css.load_from_string(
        "scrolledwindow.columba-viewer { background-color: @window_bg_color; }\n\
         .tab-strip { background-color: alpha(@window_fg_color, 0.04); border-radius: 8px; }\n\
         .tab { padding: 2px 4px; border-radius: 6px; }\n\
         .tab.active { background-color: alpha(@accent_bg_color, 0.22); }\n\
         .tab button { padding: 2px; min-width: 16px; min-height: 16px; }\n",
    );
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
        ink_toggle: ink_toggle.clone(),
        ink_mode: Rc::new(Cell::new(false)),
        note_mode: Rc::new(Cell::new(false)),
        text_box_mode: Rc::new(Cell::new(false)),
        signature_mode: Rc::new(Cell::new(false)),
        stamp_mode: Rc::new(Cell::new(false)),
        sidebar_revealer,
        sidebar_toggle: sidebar_toggle.clone(),
        thumbnails_list: thumbnails_list.clone(),
        outline_list: outline_list.clone(),
        tab_bar,
        documents: RefCell::new(Vec::new()),
        active_tab: Cell::new(0),
        next_document_id: Cell::new(0),
        settings: RefCell::new(Settings::load()),
        generation: Cell::new(0),
        printing: Cell::new(false),
        ocr_running: Cell::new(false),
    });
    CURRENT_VIEWER.with(|slot| *slot.borrow_mut() = Some(viewer.clone()));
    if let Err(error) = agent::start() {
        eprintln!("columba: agent socket unavailable: {error}");
    }
    window.connect_is_active_notify(|window| {
        if window.is_active() {
            agent::mark_active();
        }
    });

    let weak = Rc::downgrade(&viewer);
    open_button.connect_clicked(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.open_dialog();
        }
    });
    let weak = Rc::downgrade(&viewer);
    sidebar_toggle.connect_toggled(move |toggle| {
        if let Some(viewer) = weak.upgrade() {
            viewer.sidebar_revealer.set_reveal_child(toggle.is_active());
            if toggle.is_active() {
                viewer.start_thumbnails();
            }
        }
    });
    let weak = Rc::downgrade(&viewer);
    ink_toggle.connect_toggled(move |toggle| {
        if let Some(viewer) = weak.upgrade() {
            let active = toggle.is_active();
            viewer.ink_mode.set(active);
            if active {
                viewer.note_mode.set(false);
                viewer.text_box_mode.set(false);
                viewer.signature_mode.set(false);
                viewer.stamp_mode.set(false);
                viewer.status.set_text("Ink mode: drag on a page to draw");
            } else if viewer.status.text().starts_with("Ink mode:") {
                viewer.status.set_text("Ink mode off");
            }
        }
    });
    let weak = Rc::downgrade(&viewer);
    thumbnails_list.connect_row_selected(move |_, row| {
        if let Some(viewer) = weak.upgrade()
            && let Some(row) = row
        {
            viewer.goto_page(row.index().max(0) as usize);
        }
    });
    let weak = Rc::downgrade(&viewer);
    outline_list.connect_row_selected(move |_, row| {
        if let Some(viewer) = weak.upgrade()
            && let Some(row) = row
        {
            viewer.goto_outline_index(row.index().max(0) as usize);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let copy_popover = menu_popover.clone();
    copy_page_button.connect_clicked(move |_| {
        copy_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.copy_page_text();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let rotate_popover = menu_popover.clone();
    rotate_page_right_button.connect_clicked(move |_| {
        rotate_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.rotate_active_page(90, false);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let rotate_popover = menu_popover.clone();
    rotate_page_left_button.connect_clicked(move |_| {
        rotate_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.rotate_active_page(-90, false);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let rotate_popover = menu_popover.clone();
    rotate_all_button.connect_clicked(move |_| {
        rotate_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.rotate_active_page(90, true);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let delete_popover = menu_popover.clone();
    delete_page_button.connect_clicked(move |_| {
        delete_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.confirm_delete_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let move_up_popover = menu_popover.clone();
    move_page_up_button.connect_clicked(move |_| {
        move_up_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.move_active_page(-1);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let move_down_popover = menu_popover.clone();
    move_page_down_button.connect_clicked(move |_| {
        move_down_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.move_active_page(1);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let extract_popover = menu_popover.clone();
    extract_page_button.connect_clicked(move |_| {
        extract_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.extract_current_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let merge_popover = menu_popover.clone();
    merge_button.connect_clicked(move |_| {
        merge_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.merge_document();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let split_popover = menu_popover.clone();
    split_button.connect_clicked(move |_| {
        split_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.split_after_current_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let form_popover = menu_popover.clone();
    form_button.connect_clicked(move |_| {
        form_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.show_form_fields();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let ocr_popover = menu_popover.clone();
    ocr_button.connect_clicked(move |_| {
        ocr_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.ocr_current_page();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let recent_popover = menu_popover.clone();
    recent_button.connect_clicked(move |_| {
        recent_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.show_recent_documents();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let settings_popover = menu_popover.clone();
    settings_button.connect_clicked(move |_| {
        settings_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.show_settings();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let help_popover = menu_popover.clone();
    help_button.connect_clicked(move |_| {
        help_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.show_help();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let about_popover = menu_popover.clone();
    about_button.connect_clicked(move |_| {
        about_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.show_about();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let highlight_popover = annotate_popover.clone();
    highlight_button.connect_clicked(move |_| {
        highlight_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.annotate_selection(pdf::MarkupKind::Highlight);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let underline_popover = annotate_popover.clone();
    underline_button.connect_clicked(move |_| {
        underline_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.annotate_selection(pdf::MarkupKind::Underline);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let strikeout_popover = annotate_popover.clone();
    strikeout_button.connect_clicked(move |_| {
        strikeout_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.annotate_selection(pdf::MarkupKind::Strikeout);
        }
    });
    let weak = Rc::downgrade(&viewer);
    let note_popover = annotate_popover.clone();
    note_button.connect_clicked(move |_| {
        note_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.start_note_mode();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let text_box_popover = annotate_popover.clone();
    text_box_button.connect_clicked(move |_| {
        text_box_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.start_text_box_mode();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let signature_popover = annotate_popover.clone();
    signature_button.connect_clicked(move |_| {
        signature_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.start_signature_mode();
        }
    });
    let weak = Rc::downgrade(&viewer);
    let stamp_popover = annotate_popover.clone();
    stamp_button.connect_clicked(move |_| {
        stamp_popover.popdown();
        if let Some(viewer) = weak.upgrade() {
            viewer.start_stamp_mode();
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
                if viewer.note_mode.get() {
                    viewer.note_mode.set(false);
                    viewer.status.set_text("Note mode off");
                } else if viewer.text_box_mode.get() {
                    viewer.text_box_mode.set(false);
                    viewer.status.set_text("Text box mode off");
                } else if viewer.signature_mode.get() {
                    viewer.signature_mode.set(false);
                    viewer.status.set_text("Signature mode off");
                } else if viewer.stamp_mode.get() {
                    viewer.stamp_mode.set(false);
                    viewer.status.set_text("Stamp mode off");
                } else if viewer.ink_toggle.is_active() {
                    viewer.ink_toggle.set_active(false);
                } else if viewer.window.is_fullscreen() {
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
            gtk::gdk::Key::F9 => {
                let active = !viewer.sidebar_toggle.is_active();
                viewer.sidebar_toggle.set_active(active);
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
            gtk::gdk::Key::c | gtk::gdk::Key::C => {
                if modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                    viewer.copy_page_text();
                } else {
                    viewer.copy_selected_text();
                }
                glib::Propagation::Stop
            }
            gtk::gdk::Key::comma => {
                viewer.show_settings();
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
        viewer.open_document(path);
        true
    });
    window.add_controller(drop_target);

    let weak = Rc::downgrade(&viewer);
    window.connect_close_request(move |_| {
        if let Some(viewer) = weak.upgrade() {
            viewer.save_position();
            viewer.cleanup_render_cache();
        }
        CURRENT_VIEWER.with(|slot| *slot.borrow_mut() = None);
        glib::Propagation::Proceed
    });

    if let Some(path) = initial_path() {
        viewer.open_document(path);
    }
    window.present();
    let weak = Rc::downgrade(&viewer);
    glib::timeout_add_local_once(Duration::from_millis(80), move || {
        if let Some(viewer) = weak.upgrade()
            && !viewer.documents.borrow().is_empty()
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
        let initial_directory = self
            .settings
            .borrow()
            .open_directory
            .clone()
            .filter(|directory| std::path::Path::new(directory).is_dir())
            .or_else(|| {
                self.documents
                    .borrow()
                    .get(self.active_tab.get())
                    .and_then(|document| document.path.parent())
                    .filter(|directory| directory.is_dir())
                    .map(|directory| directory.display().to_string())
            })
            .or_else(|| Some(glib::home_dir().display().to_string()));
        if let Some(directory) = initial_directory {
            let initial = gio::File::for_path(directory);
            dialog.set_initial_folder(Some(&initial));
        }
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Documents"));
        for extension in documents::SUPPORTED_EXTENSIONS {
            filter.add_suffix(extension);
        }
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
                viewer.open_document(path);
            }
        });
    }

    fn open_document(self: &Rc<Self>, path: PathBuf) {
        if let Err(error) = self.open_document_result(path) {
            self.status.set_text(&error);
        }
    }

    fn open_document_result(self: &Rc<Self>, path: PathBuf) -> Result<(), String> {
        if documents::is_pdf(&path) {
            return self.open_pdf_from(path, None);
        }
        if !documents::is_supported(&path) {
            return Err(format!(
                "Unsupported document type: {}",
                self.title_for(&path)
            ));
        }
        self.status
            .set_text(&format!("Converting {}…", self.title_for(&path)));
        let cache = glib::user_cache_dir().join("columba-converted");
        match documents::convert_to_pdf(&path, &cache) {
            Ok(pdf) => {
                self.open_pdf_from(pdf, Some(path.clone()))?;
                self.record_recent(&path);
                self.status.set_text("Opened converted document");
                Ok(())
            }
            Err(error) => Err(format!("Could not open document: {error}")),
        }
    }

    fn open_pdf_from(
        self: &Rc<Self>,
        path: PathBuf,
        source_path: Option<PathBuf>,
    ) -> Result<(), String> {
        self.save_position();
        if let Some(index) = self
            .documents
            .borrow()
            .iter()
            .position(|document| document.path == path)
        {
            self.active_tab.set(index);
            self.show_active_document();
            self.rebuild_tabs();
            return Ok(());
        }
        let info = match pdf::inspect(&path) {
            Ok(info) => info,
            Err(error) => return Err(format!("Could not open PDF: {error}")),
        };
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let temp_dir =
            glib::user_cache_dir().join(format!("columba-{}-{timestamp}", std::process::id()));
        if let Err(error) = std::fs::create_dir_all(&temp_dir) {
            return Err(format!("Could not create render cache: {error}"));
        }
        let outline = pdf::extract_outline(&path);
        let text_layout = pdf::extract_text_layout(&path);
        let page_texts = text_layout.page_texts();
        let page_sizes = text_layout.page_sizes.clone();
        let notes = pdf::extract_notes(&path);
        let target_width = self.page_target_width();
        let page_height = ((target_width as f64) * info.aspect).round().max(120.0) as i32;
        let thumbnail_height = (160.0 * info.aspect).round().max(60.0) as i32;
        let mut pages = Vec::with_capacity(info.pages);
        for index in 0..info.pages {
            let picture = gtk::Picture::new();
            picture.set_can_shrink(true);
            picture.set_content_fit(gtk::ContentFit::Contain);
            picture.set_size_request(target_width as i32, page_height);
            picture.set_halign(gtk::Align::Center);
            picture.add_css_class("page");
            let thumbnail = gtk::Picture::new();
            thumbnail.set_can_shrink(true);
            thumbnail.set_content_fit(gtk::ContentFit::Contain);
            thumbnail.set_size_request(160, thumbnail_height);
            thumbnail.set_halign(gtk::Align::Center);
            thumbnail.add_css_class("thumbnail");
            let words = Rc::new(text_layout.pages.get(index).cloned().unwrap_or_default());
            let page_size = text_layout
                .page_sizes
                .get(index)
                .copied()
                .unwrap_or((612.0, 612.0 * info.aspect));
            let selection_area = gtk::DrawingArea::new();
            selection_area.set_size_request(target_width as i32, page_height);
            selection_area.set_hexpand(true);
            selection_area.set_vexpand(true);
            selection_area.add_css_class("text-layer");
            let weak_viewer = Rc::downgrade(self);
            let ink_finished = Rc::new(move |points: Vec<[f64; 2]>| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.save_ink(index, points);
                }
            });
            let weak_viewer = Rc::downgrade(self);
            let note_finished = Rc::new(move |rect: [f64; 4]| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.prompt_note(index, rect);
                }
            });
            let weak_viewer = Rc::downgrade(self);
            let note_opened = Rc::new(move |contents: String| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.show_note(contents);
                }
            });
            let weak_viewer = Rc::downgrade(self);
            let text_box_finished = Rc::new(move |rect: [f64; 4]| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.prompt_text_box(index, rect);
                }
            });
            let weak_viewer = Rc::downgrade(self);
            let signature_finished = Rc::new(move |rect: [f64; 4]| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.prompt_signature(index, rect);
                }
            });
            let weak_viewer = Rc::downgrade(self);
            let stamp_finished = Rc::new(move |rect: [f64; 4]| {
                if let Some(viewer) = weak_viewer.upgrade() {
                    viewer.prompt_stamp(index, rect);
                }
            });
            let selection = Rc::new(PageSelection {
                area: selection_area.clone(),
                words,
                page_width: page_size.0,
                page_height: page_size.1,
                ink_mode: self.ink_mode.clone(),
                ink_path: RefCell::new(Vec::new()),
                ink_finished,
                note_mode: self.note_mode.clone(),
                note_finished,
                notes: Rc::new(RefCell::new(notes.get(index).cloned().unwrap_or_default())),
                note_opened,
                text_box_mode: self.text_box_mode.clone(),
                text_box_finished,
                signature_mode: self.signature_mode.clone(),
                signature_finished,
                stamp_mode: self.stamp_mode.clone(),
                stamp_finished,
                anchor: Cell::new(None),
                focus: Cell::new(None),
                drag_start: Cell::new((0.0, 0.0)),
            });
            let weak_selection = Rc::downgrade(&selection);
            selection_area.set_draw_func(move |_, cr, width, height| {
                if let Some(selection) = weak_selection.upgrade() {
                    selection.draw(cr, width, height);
                }
            });
            let gesture = gtk::GestureDrag::new();
            gesture.set_button(gtk::gdk::BUTTON_PRIMARY);
            let weak_selection = Rc::downgrade(&selection);
            gesture.connect_drag_begin(move |_, x, y| {
                if let Some(selection) = weak_selection.upgrade() {
                    selection.drag_start.set((x, y));
                    if selection.note_mode.get() {
                        selection.note_mode.set(false);
                        let rect = selection.note_rect_at(x, y);
                        (selection.note_finished)(rect);
                        return;
                    }
                    if selection.text_box_mode.get() {
                        selection.text_box_mode.set(false);
                        let rect = selection.text_box_rect_at(x, y);
                        (selection.text_box_finished)(rect);
                        return;
                    }
                    if selection.signature_mode.get() {
                        selection.signature_mode.set(false);
                        let rect = selection.annotation_rect_at(x, y, 280.0, 48.0);
                        (selection.signature_finished)(rect);
                        return;
                    }
                    if selection.stamp_mode.get() {
                        selection.stamp_mode.set(false);
                        let rect = selection.annotation_rect_at(x, y, 200.0, 60.0);
                        (selection.stamp_finished)(rect);
                        return;
                    }
                    if selection.ink_mode.get() {
                        selection.ink_path.borrow_mut().clear();
                        selection.ink_path.borrow_mut().push((x, y));
                        selection.area.queue_draw();
                        return;
                    }
                    if let Some(contents) = selection.note_at(x, y) {
                        (selection.note_opened)(contents);
                        return;
                    }
                    selection.anchor.set(None);
                    selection.focus.set(None);
                    if let Some(word) = selection.word_at(x, y) {
                        selection.anchor.set(Some(word));
                        selection.focus.set(Some(word));
                    }
                    selection.area.queue_draw();
                }
            });
            let weak_selection = Rc::downgrade(&selection);
            gesture.connect_drag_update(move |_, offset_x, offset_y| {
                if let Some(selection) = weak_selection.upgrade() {
                    let (start_x, start_y) = selection.drag_start.get();
                    if selection.ink_mode.get() {
                        selection
                            .ink_path
                            .borrow_mut()
                            .push((start_x + offset_x, start_y + offset_y));
                        selection.area.queue_draw();
                        return;
                    }
                    if let Some(word) = selection.word_at(start_x + offset_x, start_y + offset_y) {
                        selection.focus.set(Some(word));
                        selection.area.queue_draw();
                    }
                }
            });
            let weak_selection = Rc::downgrade(&selection);
            gesture.connect_drag_end(move |_, _, _| {
                if let Some(selection) = weak_selection.upgrade() {
                    selection.finish_ink();
                }
            });
            selection_area.add_controller(gesture);
            let overlay = gtk::Overlay::new();
            overlay.set_child(Some(&picture));
            overlay.add_overlay(&selection_area);
            pages.push(PageView {
                overlay,
                picture,
                thumbnail,
                selection,
                rendered: Cell::new(false),
                pending: Cell::new(false),
            });
        }

        let key = path.to_string_lossy().to_string();
        let remember_position = self.settings.borrow().remember_position;
        let start_page = if remember_position {
            self.settings
                .borrow()
                .page_positions
                .get(&key)
                .copied()
                .unwrap_or(0)
        } else {
            0
        }
        .min(info.pages.saturating_sub(1));
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let title = self.title_for(&path);
        let id = self.next_document_id.get() + 1;
        self.next_document_id.set(id);
        self.documents.borrow_mut().push(Document {
            id,
            path: path.clone(),
            source_path: source_path.unwrap_or_else(|| path.clone()),
            key,
            title,
            page_count: info.pages,
            aspect: info.aspect,
            pages,
            page_texts,
            page_sizes,
            temp_dir,
            target_width: Cell::new(target_width),
            current_page: Cell::new(start_page),
            generation,
            search_query: RefCell::new(String::new()),
            search_page: Cell::new(0),
            outline,
            thumbnails_started: Cell::new(false),
        });
        let index = self.documents.borrow().len() - 1;
        self.active_tab.set(index);
        self.record_recent(&path);
        self.show_active_document();
        Ok(())
    }

    fn show_active_document(self: &Rc<Self>) {
        while let Some(child) = self.pages_box.first_child() {
            self.pages_box.remove(&child);
        }
        let state = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.title.set_text("Columba");
                self.window.set_title(Some("Columba"));
                self.page_total.set_text("/ 0");
                self.page_entry.set_text("");
                self.status.set_text("Open a PDF to begin");
                self.rebuild_sidebar_lists();
                self.rebuild_tabs();
                return;
            };
            for page in &document.pages {
                self.pages_box.append(&page.overlay);
            }
            (
                document.title.clone(),
                document.page_count,
                document.path.clone(),
                document.current_page.get(),
            )
        };
        let (title, page_count, path, current_page) = state;
        self.title.set_text(&title);
        self.window.set_title(Some(&format!("{title} — Columba")));
        self.page_total.set_text(&format!("/ {page_count}"));
        self.page_entry.set_text(&(current_page + 1).to_string());
        self.status
            .set_text(&format!("{page_count} pages · {}", path.display()));
        self.rebuild_sidebar_lists();
        self.rebuild_tabs();
        self.scrolled.vadjustment().set_value(0.0);
        self.goto_page(current_page);
        self.update_visible_pages();
        if self.sidebar_toggle.is_active() {
            self.start_thumbnails();
        }
    }

    fn rebuild_sidebar_lists(&self) {
        while let Some(child) = self.thumbnails_list.first_child() {
            self.thumbnails_list.remove(&child);
        }
        while let Some(child) = self.outline_list.first_child() {
            self.outline_list.remove(&child);
        }
        let documents = self.documents.borrow();
        let Some(document) = documents.get(self.active_tab.get()) else {
            return;
        };
        for (index, page) in document.pages.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            let row_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(8);
            row_box.set_margin_end(8);
            row_box.append(&page.thumbnail);
            let label = gtk::Label::new(Some(&(index + 1).to_string()));
            label.add_css_class("dim-label");
            row_box.append(&label);
            row.set_child(Some(&row_box));
            self.thumbnails_list.append(&row);
        }
        if document.outline.is_empty() {
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            let label = gtk::Label::new(Some("No document outline"));
            label.add_css_class("dim-label");
            label.set_margin_top(12);
            label.set_margin_bottom(12);
            label.set_margin_start(8);
            label.set_margin_end(8);
            label.set_xalign(0.0);
            row.set_child(Some(&label));
            self.outline_list.append(&row);
        } else {
            for entry in &document.outline {
                let row = gtk::ListBoxRow::new();
                let label = gtk::Label::new(Some(&entry.title));
                label.set_xalign(0.0);
                label.set_margin_top(6);
                label.set_margin_bottom(6);
                label.set_margin_start(8 + (entry.depth.min(6) as i32) * 14);
                label.set_margin_end(8);
                label.set_tooltip_text(Some(&format!("Page {}", entry.page + 1)));
                row.set_child(Some(&label));
                self.outline_list.append(&row);
            }
        }
    }

    fn rebuild_tabs(self: &Rc<Self>) {
        while let Some(child) = self.tab_bar.first_child() {
            self.tab_bar.remove(&child);
        }
        let documents = self.documents.borrow();
        for (index, document) in documents.iter().enumerate() {
            let tab = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            tab.set_margin_top(2);
            tab.set_margin_bottom(2);
            tab.set_margin_start(4);
            tab.set_margin_end(4);
            tab.add_css_class("tab");
            if index == self.active_tab.get() {
                tab.add_css_class("active");
            }
            tab.set_tooltip_text(Some(&document.path.display().to_string()));
            let label = gtk::Label::new(Some(&document.title));
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(24);
            let close = gtk::Button::from_icon_name("window-close-symbolic");
            close.add_css_class("flat");
            close.set_tooltip_text(Some("Close tab"));
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            click.connect_pressed(move |_, _, _, _| {
                if let Some(viewer) = weak.upgrade() {
                    viewer.activate_tab(index);
                }
            });
            tab.add_controller(click);
            let weak = Rc::downgrade(self);
            close.connect_clicked(move |_| {
                if let Some(viewer) = weak.upgrade() {
                    viewer.close_tab(index);
                }
            });
            tab.append(&label);
            tab.append(&close);
            self.tab_bar.append(&tab);
        }
    }

    fn activate_tab(self: &Rc<Self>, index: usize) {
        if index >= self.documents.borrow().len() || index == self.active_tab.get() {
            return;
        }
        self.save_position();
        self.active_tab.set(index);
        self.show_active_document();
    }

    fn close_tab(self: &Rc<Self>, index: usize) {
        if index >= self.documents.borrow().len() {
            return;
        }
        self.save_position();
        let removed = self.documents.borrow_mut().remove(index);
        let _ = std::fs::remove_dir_all(&removed.temp_dir);
        let count = self.documents.borrow().len();
        if count == 0 {
            self.active_tab.set(0);
        } else {
            let active = self.active_tab.get();
            let new_active = if index < active {
                active - 1
            } else if index == active {
                active.min(count - 1)
            } else {
                active
            };
            self.active_tab.set(new_active.min(count - 1));
        }
        self.show_active_document();
    }

    fn record_recent(&self, path: &Path) {
        if path.starts_with(glib::user_cache_dir()) {
            return;
        }
        let key = path.to_string_lossy().to_string();
        let mut settings = self.settings.borrow_mut();
        settings.recent_documents.retain(|recent| recent != &key);
        settings.recent_documents.insert(0, key);
        settings.recent_documents.truncate(12);
        if let Some(directory) = path.parent().filter(|directory| directory.is_dir()) {
            settings.open_directory = Some(directory.display().to_string());
        }
        settings.save();
    }

    fn save_position(&self) {
        if !self.settings.borrow().remember_position {
            return;
        }
        let (key, page) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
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
        for document in std::mem::take(&mut *self.documents.borrow_mut()) {
            let _ = std::fs::remove_dir_all(&document.temp_dir);
        }
    }

    fn current_page_for_scroll(&self) -> Option<usize> {
        let documents = self.documents.borrow();
        let document = documents.get(self.active_tab.get())?;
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
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.current_page.get() != page
        };
        if changed {
            if let Some(document) = self.documents.borrow().get(self.active_tab.get()) {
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
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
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
                let documents = self.documents.borrow();
                let Some(document) = documents.get(self.active_tab.get()) else {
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
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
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
            let documents = self.documents.borrow();
            let Some(document) = documents
                .iter()
                .find(|document| document.generation == generation)
            else {
                return;
            };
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
                    if let Some(document) = self
                        .documents
                        .borrow()
                        .iter()
                        .find(|document| document.generation == generation)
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

    fn start_thumbnails(self: &Rc<Self>) {
        let Some((path, directory, page_count, generation)) = ({
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            if document.thumbnails_started.replace(true) {
                return;
            }
            Some((
                document.path.clone(),
                document.temp_dir.clone(),
                document.page_count,
                document.generation,
            ))
        }) else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for page in 1..=page_count {
                let result = pdf::render_thumbnail(&path, page, &directory);
                let failed = result.is_err();
                if sender.send((page, result)).is_err() || failed {
                    break;
                }
            }
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(80), move || {
            let mut disconnected = false;
            loop {
                match receiver.try_recv() {
                    Ok((page, result)) => {
                        if let Some(viewer) = weak.upgrade() {
                            viewer.finish_thumbnail(generation, page, result);
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    fn finish_thumbnail(
        self: &Rc<Self>,
        generation: u64,
        page: usize,
        result: Result<PathBuf, String>,
    ) {
        let Some(thumbnail) = ({
            let documents = self.documents.borrow();
            let Some(document) = documents
                .iter()
                .find(|document| document.generation == generation)
            else {
                return;
            };
            document
                .pages
                .get(page.saturating_sub(1))
                .map(|page| page.thumbnail.clone())
        }) else {
            return;
        };
        match result {
            Ok(path) => {
                if let Ok(texture) = gtk::gdk::Texture::from_filename(&path) {
                    thumbnail.set_paintable(Some(&texture));
                }
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not render thumbnail: {error}"));
            }
        }
    }

    fn goto_outline_index(self: &Rc<Self>, index: usize) {
        let page = {
            let documents = self.documents.borrow();
            documents
                .get(self.active_tab.get())
                .and_then(|document| document.outline.get(index))
                .map(|entry| entry.page)
        };
        if let Some(page) = page {
            self.goto_page(page);
        }
    }

    fn goto_page(self: &Rc<Self>, page: usize) {
        let (page, page_count, page_top, page_height, width) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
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
        if let Some(document) = self.documents.borrow().get(self.active_tab.get()) {
            document.current_page.set(page);
        }
    }

    fn goto_last_page(self: &Rc<Self>) {
        let count = self
            .documents
            .borrow()
            .get(self.active_tab.get())
            .map(|document| document.page_count);
        if let Some(count) = count {
            self.goto_page(count - 1);
        }
    }

    fn previous_page(self: &Rc<Self>) {
        let page = self
            .documents
            .borrow()
            .get(self.active_tab.get())
            .map(|document| document.current_page.get());
        if let Some(page) = page {
            self.goto_page(page.saturating_sub(1));
        }
    }

    fn next_page(self: &Rc<Self>) {
        let (page, count) = self
            .documents
            .borrow()
            .get(self.active_tab.get())
            .map(|document| (document.current_page.get(), document.page_count))
            .unwrap_or((0, 0));
        if count > 0 {
            self.goto_page((page + 1).min(count - 1));
        }
    }

    fn zoom_by(self: &Rc<Self>, factor: f64) {
        let current = self
            .documents
            .borrow()
            .get(self.active_tab.get())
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
            let mut documents = self.documents.borrow_mut();
            let Some(document) = documents.get_mut(self.active_tab.get()) else {
                return;
            };
            document.target_width.set(width);
            let page_height = document.page_height();
            for page in &document.pages {
                page.picture.set_size_request(width as i32, page_height);
                page.selection
                    .area
                    .set_size_request(width as i32, page_height);
            }
            page_height
        };
        let _ = page_height;
        self.goto_page(current_page);
        self.update_visible_pages();
    }

    fn reset_search(&self) {
        if let Some(document) = self.documents.borrow().get(self.active_tab.get()) {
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
        let wrap = self.settings.borrow().search_wrap;
        let found = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            let same_query = document.search_query.borrow().as_str() == query;
            let start = if same_query {
                (document.search_page.get() + 1) % document.page_count
            } else {
                document.current_page.get()
            };
            let pages: Vec<usize> = if wrap {
                (0..document.page_count)
                    .map(|offset| (start + offset) % document.page_count)
                    .collect()
            } else {
                (start..document.page_count).collect()
            };
            pages
                .into_iter()
                .find(|page| {
                    document
                        .page_texts
                        .get(*page)
                        .is_some_and(|text| text.to_lowercase().contains(&query))
                })
                .map(|page| (page, same_query))
        };
        if let Some((page, same_query)) = found {
            if let Some(document) = self.documents.borrow().get(self.active_tab.get()) {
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

    fn set_clipboard_text(&self, text: &str) -> bool {
        let Some(display) = gtk::gdk::Display::default() else {
            self.status.set_text("No display clipboard available");
            return false;
        };
        display.clipboard().set_text(text);
        true
    }

    fn copy_page_text(self: &Rc<Self>) {
        let text = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document
                .page_texts
                .get(document.current_page.get())
                .cloned()
                .unwrap_or_default()
        };
        if text.trim().is_empty() {
            self.status.set_text("This page has no extractable text");
            return;
        }
        if self.set_clipboard_text(&text) {
            self.status.set_text("Copied page text");
        }
    }

    fn rotate_active_page(self: &Rc<Self>, delta: i32, all_pages: bool) {
        let (path, page_index) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.path.clone(), document.current_page.get())
        };
        let target = if all_pages { None } else { Some(page_index) };
        match pdf::rotate_pages(&path, target, delta) {
            Ok(()) => {
                self.status.set_text(if all_pages {
                    "Rotated all pages"
                } else {
                    "Rotated page"
                });
                self.reload_document(path, page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not rotate page: {error}"));
            }
        }
    }

    fn reload_document(self: &Rc<Self>, path: PathBuf, page_index: usize) {
        let source_path = {
            let documents = self.documents.borrow();
            documents
                .iter()
                .find(|document| document.path == path)
                .map(|document| document.source_path.clone())
        };
        let index = self
            .documents
            .borrow()
            .iter()
            .position(|document| document.path == path);
        if let Some(index) = index {
            self.close_tab(index);
        }
        if let Err(error) = self.open_pdf_from(path, source_path) {
            self.status.set_text(&error);
            return;
        }
        self.goto_page(page_index);
    }

    fn confirm_delete_page(self: &Rc<Self>) {
        let (page_index, page_count) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.current_page.get(), document.page_count)
        };
        if page_count <= 1 {
            self.status.set_text("A PDF must keep at least one page");
            return;
        }
        let dialog = adw::MessageDialog::builder()
            .transient_for(&self.window)
            .modal(true)
            .heading("Delete this page?")
            .body(format!(
                "Page {} will be removed from the PDF.",
                page_index + 1
            ))
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("delete", "Delete Page");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.present();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let response = dialog.choose_future().await;
            if response.as_str() == "delete"
                && let Some(viewer) = weak.upgrade()
            {
                viewer.delete_current_page(page_index);
            }
        });
    }

    fn delete_current_page(self: &Rc<Self>, page_index: usize) {
        let path = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.path.clone()
        };
        match pdf::delete_page(&path, page_index) {
            Ok(()) => {
                self.status.set_text("Deleted page");
                self.reload_document(path, page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not delete page: {error}"));
            }
        }
    }

    fn move_active_page(self: &Rc<Self>, offset: i32) {
        let (path, page_index, page_count) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (
                document.path.clone(),
                document.current_page.get(),
                document.page_count,
            )
        };
        let target = page_index as i32 + offset;
        if target < 0 || target >= page_count as i32 {
            self.status.set_text(if offset < 0 {
                "Page is already first"
            } else {
                "Page is already last"
            });
            return;
        }
        let target = target as usize;
        match pdf::move_page(&path, page_index, target) {
            Ok(()) => {
                self.status.set_text(if offset < 0 {
                    "Moved page up"
                } else {
                    "Moved page down"
                });
                self.reload_document(path, target);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not move page: {error}"));
            }
        }
    }

    fn extract_current_page(self: &Rc<Self>) {
        let (path, page_index) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.path.clone(), document.current_page.get())
        };
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Extract Current Page");
        dialog.set_modal(true);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "document".to_string());
        dialog.set_initial_name(Some(&format!("{stem}-page-{}.pdf", page_index + 1)));
        if let Some(parent) = path.parent() {
            dialog.set_initial_folder(Some(&gio::File::for_path(parent)));
        }
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let Ok(file) = dialog.save_future(Some(&window)).await else {
                return;
            };
            let Some(output) = file.path() else {
                return;
            };
            let Some(viewer) = weak.upgrade() else {
                return;
            };
            match pdf::extract_page(&path, page_index, &output) {
                Ok(()) => viewer
                    .status
                    .set_text(&format!("Extracted page to {}", output.display())),
                Err(error) => viewer
                    .status
                    .set_text(&format!("Could not extract page: {error}")),
            }
        });
    }

    fn merge_document(self: &Rc<Self>) {
        let (path, page_index) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.path.clone(), document.current_page.get())
        };
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Merge PDF");
        dialog.set_modal(true);
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("PDF documents"));
        filter.add_suffix("pdf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        dialog.set_filters(Some(&filters));
        if let Some(parent) = path.parent() {
            dialog.set_initial_folder(Some(&gio::File::for_path(parent)));
        }
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let Ok(file) = dialog.open_future(Some(&window)).await else {
                return;
            };
            let Some(source) = file.path() else {
                return;
            };
            let Some(viewer) = weak.upgrade() else {
                return;
            };
            match pdf::merge_pdf(&path, &source) {
                Ok(pages) => {
                    viewer.reload_document(path, page_index);
                    viewer.status.set_text(&format!("Merged {pages} pages"));
                }
                Err(error) => viewer
                    .status
                    .set_text(&format!("Could not merge PDF: {error}")),
            }
        });
    }

    fn split_after_current_page(self: &Rc<Self>) {
        let (path, page_index, page_count) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (
                document.path.clone(),
                document.current_page.get(),
                document.page_count,
            )
        };
        if page_index + 1 >= page_count {
            self.status
                .set_text("There are no pages after the current page");
            return;
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Split After Current Page");
        dialog.set_modal(true);
        if let Some(parent) = path.parent() {
            dialog.set_initial_folder(Some(&gio::File::for_path(parent)));
        }
        let weak = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let Ok(folder) = dialog.select_folder_future(Some(&window)).await else {
                return;
            };
            let Some(directory) = folder.path() else {
                return;
            };
            let Some(viewer) = weak.upgrade() else {
                return;
            };
            match pdf::split_document_after(&path, page_index, &directory) {
                Ok(outputs) => viewer.status.set_text(&format!(
                    "Split into {} PDFs in {}",
                    outputs.len(),
                    directory.display()
                )),
                Err(error) => viewer
                    .status
                    .set_text(&format!("Could not split PDF: {error}")),
            }
        });
    }

    fn show_form_fields(self: &Rc<Self>) {
        let (path, page_index) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.path.clone(), document.current_page.get())
        };
        let fields = match pdf::read_form_fields(&path) {
            Ok(fields) => fields,
            Err(error) => {
                self.status
                    .set_text(&format!("Could not read form fields: {error}"));
                return;
            }
        };
        let fields: Vec<_> = fields
            .into_iter()
            .filter(|field| {
                matches!(
                    field.kind,
                    pdf::FormFieldKind::Text
                        | pdf::FormFieldKind::Checkbox
                        | pdf::FormFieldKind::Radio
                        | pdf::FormFieldKind::Choice
                )
            })
            .collect();
        if fields.is_empty() {
            self.status.set_text("No editable form fields found");
            return;
        }
        let window = adw::Window::builder()
            .title("Fill Form Fields")
            .transient_for(&self.window)
            .modal(true)
            .default_width(540)
            .default_height(480)
            .build();
        let header = adw::HeaderBar::new();
        let cancel = gtk::Button::with_label("Cancel");
        let save = gtk::Button::with_label("Save Form");
        save.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&save);
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        group.set_title("Editable fields");
        let mut controls: Vec<(String, FormControl)> = Vec::new();
        for field in fields {
            let row = adw::ActionRow::new();
            row.set_title(&field.name);
            let control = match field.kind {
                pdf::FormFieldKind::Text => {
                    let entry = gtk::Entry::new();
                    entry.set_text(&field.value);
                    entry.set_width_chars(24);
                    row.add_suffix(&entry);
                    FormControl::Text(entry)
                }
                pdf::FormFieldKind::Checkbox => {
                    let check = gtk::CheckButton::new();
                    let active = !field.value.is_empty()
                        && !field.value.eq_ignore_ascii_case("off")
                        && !field.value.eq_ignore_ascii_case("false");
                    check.set_active(active);
                    row.add_suffix(&check);
                    FormControl::Check(check)
                }
                pdf::FormFieldKind::Radio | pdf::FormFieldKind::Choice => {
                    if field.states.is_empty() {
                        let entry = gtk::Entry::new();
                        entry.set_text(&field.value);
                        entry.set_width_chars(24);
                        row.add_suffix(&entry);
                        FormControl::Text(entry)
                    } else {
                        let labels: Vec<&str> = field
                            .states
                            .iter()
                            .map(|state| state.trim_start_matches('/'))
                            .collect();
                        let combo = gtk::DropDown::from_strings(&labels);
                        let current = field.states.iter().position(|state| {
                            state
                                .trim_start_matches('/')
                                .eq_ignore_ascii_case(field.value.trim_start_matches('/'))
                        });
                        if let Some(current) = current {
                            combo.set_selected(current as u32);
                        }
                        row.add_suffix(&combo);
                        FormControl::Choice(combo, field.states.clone())
                    }
                }
                _ => continue,
            };
            group.add(&row);
            controls.push((field.name, control));
        }
        page.add(&group);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&page));
        window.set_content(Some(&toolbar));
        window.present();

        let weak = Rc::downgrade(self);
        let window_clone = window.clone();
        let path_clone = path.clone();
        save.connect_clicked(move |_| {
            let values: Vec<(String, String)> = controls
                .iter()
                .map(|(name, control)| {
                    let value = match control {
                        FormControl::Text(entry) => entry.text().trim().to_string(),
                        FormControl::Check(check) => {
                            if check.is_active() {
                                "true".to_string()
                            } else {
                                "false".to_string()
                            }
                        }
                        FormControl::Choice(combo, states) => states
                            .get(combo.selected() as usize)
                            .cloned()
                            .unwrap_or_default(),
                    };
                    (name.clone(), value)
                })
                .collect();
            window_clone.close();
            if let Some(viewer) = weak.upgrade() {
                viewer.save_form_fields(path_clone.clone(), page_index, values);
            }
        });
        let window_clone = window.clone();
        cancel.connect_clicked(move |_| window_clone.close());
    }

    fn save_form_fields(
        self: &Rc<Self>,
        path: PathBuf,
        page_index: usize,
        values: Vec<(String, String)>,
    ) {
        match pdf::fill_form_fields(&path, &values) {
            Ok(()) => {
                self.reload_document(path, page_index);
                self.status.set_text("Saved form fields");
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save form fields: {error}"));
            }
        }
    }

    fn ocr_current_page(self: &Rc<Self>) {
        if self.ocr_running.get() {
            self.status.set_text("OCR is already running");
            return;
        }
        let (path, page_index) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                self.status.set_text("Open a PDF first");
                return;
            };
            (document.path.clone(), document.current_page.get())
        };
        self.ocr_running.set(true);
        self.status.set_text("Running OCR on this page…");
        let (sender, receiver) = mpsc::channel();
        let worker_path = path.clone();
        std::thread::spawn(move || {
            let _ = sender.send(ocr::ocr_page(&worker_path, page_index));
        });
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(150), move || {
            match receiver.try_recv() {
                Ok(result) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.ocr_running.set(false);
                        match result {
                            Ok(_) => {
                                viewer.reload_document(path.clone(), page_index);
                                viewer.status.set_text("OCR text layer added");
                            }
                            Err(error) => {
                                viewer.status.set_text(&format!("OCR failed: {error}"));
                            }
                        }
                    }
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(viewer) = weak.upgrade() {
                        viewer.ocr_running.set(false);
                        viewer.status.set_text("OCR stopped unexpectedly");
                    }
                    glib::ControlFlow::Break
                }
            }
        });
    }

    fn copy_selected_text(self: &Rc<Self>) {
        let text = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document
                .pages
                .get(document.current_page.get())
                .and_then(|page| page.selection.selected_text())
        };
        let Some(text) = text else {
            self.status.set_text("Select text on the page first");
            return;
        };
        if self.set_clipboard_text(&text) {
            self.status.set_text("Copied selected text");
        }
    }

    fn annotate_selection(self: &Rc<Self>, kind: pdf::MarkupKind) {
        let (path, page_index, quads, text) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            let page_index = document.current_page.get();
            let Some(page) = document.pages.get(page_index) else {
                return;
            };
            let Some(quads) = page.selection.selected_quads() else {
                self.status.set_text("Select text on the page first");
                return;
            };
            let text = page.selection.selected_text().unwrap_or_default();
            (document.path.clone(), page_index, quads, text)
        };
        let color = match kind {
            pdf::MarkupKind::Highlight => [0.976, 0.886, 0.686],
            pdf::MarkupKind::Underline => [0.537, 0.706, 0.980],
            pdf::MarkupKind::Strikeout => [0.953, 0.545, 0.659],
        };
        match pdf::add_markup_annotation(&path, page_index, kind, &quads, color, &text) {
            Ok(()) => {
                let label = match kind {
                    pdf::MarkupKind::Highlight => "Highlight",
                    pdf::MarkupKind::Underline => "Underline",
                    pdf::MarkupKind::Strikeout => "Strikeout",
                };
                self.status.set_text(&format!("{label} saved to the PDF"));
                if let Some(document) = self.documents.borrow().get(self.active_tab.get())
                    && let Some(page) = document.pages.get(page_index)
                {
                    page.selection.clear_selection();
                }
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save annotation: {error}"));
            }
        }
    }

    fn rerender_page(self: &Rc<Self>, page_index: usize) {
        let generation = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            let Some(page) = document.pages.get(page_index) else {
                return;
            };
            page.rendered.set(false);
            page.pending.set(false);
            document.generation
        };
        self.request_page_render(page_index, generation);
    }

    fn save_ink(self: &Rc<Self>, page_index: usize, points: Vec<[f64; 2]>) {
        let path = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.path.clone()
        };
        match pdf::add_ink_annotation(
            &path,
            page_index,
            std::slice::from_ref(&points),
            [0.537, 0.706, 0.980],
            1.5,
        ) {
            Ok(()) => {
                self.status.set_text("Ink saved to the PDF");
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save ink: {error}"));
            }
        }
    }

    fn start_note_mode(self: &Rc<Self>) {
        if self.documents.borrow().is_empty() {
            self.status.set_text("Open a PDF first");
            return;
        }
        self.ink_toggle.set_active(false);
        self.text_box_mode.set(false);
        self.signature_mode.set(false);
        self.stamp_mode.set(false);
        self.note_mode.set(true);
        self.status.set_text("Click a page to place a sticky note");
    }

    fn prompt_note(self: &Rc<Self>, page_index: usize, rect: [f64; 4]) {
        let window = adw::Window::builder()
            .title("Add Sticky Note")
            .transient_for(&self.window)
            .modal(true)
            .default_width(480)
            .default_height(280)
            .build();
        let header = adw::HeaderBar::new();
        let cancel = gtk::Button::with_label("Cancel");
        let add = gtk::Button::with_label("Add Note");
        add.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&add);
        let text_view = gtk::TextView::new();
        text_view.set_wrap_mode(gtk::WrapMode::WordChar);
        text_view.set_top_margin(12);
        text_view.set_bottom_margin(12);
        text_view.set_left_margin(12);
        text_view.set_right_margin(12);
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&text_view));
        scrolled.set_vexpand(true);
        scrolled.add_css_class("card");
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scrolled));
        window.set_content(Some(&toolbar));
        window.present();

        let weak = Rc::downgrade(self);
        let window_clone = window.clone();
        add.connect_clicked(move |_| {
            let buffer = text_view.buffer();
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .trim()
                .to_string();
            if text.is_empty() {
                return;
            }
            window_clone.close();
            if let Some(viewer) = weak.upgrade() {
                viewer.save_note(page_index, rect, &text);
            }
        });
        let window_clone = window.clone();
        cancel.connect_clicked(move |_| window_clone.close());
    }

    fn save_note(self: &Rc<Self>, page_index: usize, rect: [f64; 4], contents: &str) {
        let (path, selection) = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            (
                document.path.clone(),
                document
                    .pages
                    .get(page_index)
                    .map(|page| page.selection.clone()),
            )
        };
        match pdf::add_note_annotation(&path, page_index, rect, contents) {
            Ok(()) => {
                if let Some(selection) = selection {
                    selection.add_note(rect, contents.to_string());
                }
                self.status.set_text("Sticky note saved to the PDF");
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save sticky note: {error}"));
            }
        }
    }

    fn start_text_box_mode(self: &Rc<Self>) {
        if self.documents.borrow().is_empty() {
            self.status.set_text("Open a PDF first");
            return;
        }
        self.ink_toggle.set_active(false);
        self.note_mode.set(false);
        self.signature_mode.set(false);
        self.stamp_mode.set(false);
        self.text_box_mode.set(true);
        self.status.set_text("Click a page to place a text box");
    }

    fn prompt_text_box(self: &Rc<Self>, page_index: usize, rect: [f64; 4]) {
        let window = adw::Window::builder()
            .title("Add Text Box")
            .transient_for(&self.window)
            .modal(true)
            .default_width(480)
            .default_height(280)
            .build();
        let header = adw::HeaderBar::new();
        let cancel = gtk::Button::with_label("Cancel");
        let add = gtk::Button::with_label("Add Text");
        add.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&add);
        let text_view = gtk::TextView::new();
        text_view.set_wrap_mode(gtk::WrapMode::WordChar);
        text_view.set_top_margin(12);
        text_view.set_bottom_margin(12);
        text_view.set_left_margin(12);
        text_view.set_right_margin(12);
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&text_view));
        scrolled.set_vexpand(true);
        scrolled.add_css_class("card");
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scrolled));
        window.set_content(Some(&toolbar));
        window.present();

        let weak = Rc::downgrade(self);
        let window_clone = window.clone();
        add.connect_clicked(move |_| {
            let buffer = text_view.buffer();
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .trim()
                .to_string();
            if text.is_empty() {
                return;
            }
            window_clone.close();
            if let Some(viewer) = weak.upgrade() {
                viewer.save_text_box(page_index, rect, &text);
            }
        });
        let window_clone = window.clone();
        cancel.connect_clicked(move |_| window_clone.close());
    }

    fn save_text_box(self: &Rc<Self>, page_index: usize, rect: [f64; 4], contents: &str) {
        let path = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.path.clone()
        };
        match pdf::add_text_box_annotation(&path, page_index, rect, contents, 10.0) {
            Ok(()) => {
                self.status.set_text("Text box saved to the PDF");
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save text box: {error}"));
            }
        }
    }

    fn start_signature_mode(self: &Rc<Self>) {
        if self.documents.borrow().is_empty() {
            self.status.set_text("Open a PDF first");
            return;
        }
        self.ink_toggle.set_active(false);
        self.note_mode.set(false);
        self.text_box_mode.set(false);
        self.stamp_mode.set(false);
        self.signature_mode.set(true);
        self.status.set_text("Click a page to place a signature");
    }

    fn start_stamp_mode(self: &Rc<Self>) {
        if self.documents.borrow().is_empty() {
            self.status.set_text("Open a PDF first");
            return;
        }
        self.ink_toggle.set_active(false);
        self.note_mode.set(false);
        self.text_box_mode.set(false);
        self.signature_mode.set(false);
        self.stamp_mode.set(true);
        self.status.set_text("Click a page to place a stamp");
    }

    fn prompt_one_line_text<F>(
        self: &Rc<Self>,
        title: &str,
        action_label: &str,
        placeholder: &str,
        initial: &str,
        callback: F,
    ) where
        F: Fn(&Rc<Self>, String) + 'static,
    {
        let window = adw::Window::builder()
            .title(title)
            .transient_for(&self.window)
            .modal(true)
            .default_width(420)
            .default_height(160)
            .build();
        let header = adw::HeaderBar::new();
        let cancel = gtk::Button::with_label("Cancel");
        let add = gtk::Button::with_label(action_label);
        add.add_css_class("suggested-action");
        header.pack_start(&cancel);
        header.pack_end(&add);
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(placeholder));
        entry.set_text(initial);
        entry.set_margin_top(18);
        entry.set_margin_bottom(18);
        entry.set_margin_start(18);
        entry.set_margin_end(18);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&entry);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        window.set_content(Some(&toolbar));
        window.present();

        let weak = Rc::downgrade(self);
        let window_clone = window.clone();
        let entry_clone = entry.clone();
        add.connect_clicked(move |_| {
            let text = entry_clone.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            window_clone.close();
            if let Some(viewer) = weak.upgrade() {
                callback(&viewer, text);
            }
        });
        let window_clone = window.clone();
        cancel.connect_clicked(move |_| window_clone.close());
    }

    fn prompt_signature(self: &Rc<Self>, page_index: usize, rect: [f64; 4]) {
        self.prompt_one_line_text(
            "Add Signature",
            "Add Signature",
            "Type your signature",
            "",
            move |viewer, text| {
                viewer.save_signature(page_index, rect, &text);
            },
        );
    }

    fn prompt_stamp(self: &Rc<Self>, page_index: usize, rect: [f64; 4]) {
        self.prompt_one_line_text(
            "Add Stamp",
            "Add Stamp",
            "Stamp text",
            "APPROVED",
            move |viewer, text| {
                viewer.save_stamp(page_index, rect, &text);
            },
        );
    }

    fn save_signature(self: &Rc<Self>, page_index: usize, rect: [f64; 4], contents: &str) {
        let path = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.path.clone()
        };
        match pdf::add_signature_annotation(&path, page_index, rect, contents, 18.0) {
            Ok(()) => {
                self.status.set_text("Signature saved to the PDF");
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save signature: {error}"));
            }
        }
    }

    fn save_stamp(self: &Rc<Self>, page_index: usize, rect: [f64; 4], contents: &str) {
        let path = {
            let documents = self.documents.borrow();
            let Some(document) = documents.get(self.active_tab.get()) else {
                return;
            };
            document.path.clone()
        };
        match pdf::add_stamp_annotation(&path, page_index, rect, contents, 16.0) {
            Ok(()) => {
                self.status.set_text("Stamp saved to the PDF");
                self.rerender_page(page_index);
            }
            Err(error) => {
                self.status
                    .set_text(&format!("Could not save stamp: {error}"));
            }
        }
    }

    fn show_note(self: &Rc<Self>, contents: String) {
        let window = adw::Window::builder()
            .title("Sticky Note")
            .transient_for(&self.window)
            .modal(true)
            .default_width(420)
            .default_height(240)
            .build();
        let header = adw::HeaderBar::new();
        let close = gtk::Button::with_label("Close");
        header.pack_end(&close);
        let label = gtk::Label::new(Some(&contents));
        label.set_wrap(true);
        label.set_selectable(true);
        label.set_xalign(0.0);
        label.set_halign(gtk::Align::Start);
        label.set_margin_top(18);
        label.set_margin_bottom(18);
        label.set_margin_start(18);
        label.set_margin_end(18);
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&label));
        scrolled.set_vexpand(true);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scrolled));
        window.set_content(Some(&toolbar));
        window.present();
        let window_clone = window.clone();
        close.connect_clicked(move |_| window_clone.close());
    }

    fn print_current(self: &Rc<Self>) {
        if self.printing.get() {
            return;
        }
        let Some((path, page_count)) = self
            .documents
            .borrow()
            .get(self.active_tab.get())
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

    fn show_recent_documents(self: &Rc<Self>) {
        let window = adw::Window::builder()
            .title("Recent Documents")
            .transient_for(&self.window)
            .modal(true)
            .default_width(600)
            .default_height(420)
            .build();
        let header = adw::HeaderBar::new();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        group.set_title("Recent PDFs");
        let recent = self.settings.borrow().recent_documents.clone();
        if recent.is_empty() {
            let row = adw::ActionRow::new();
            row.set_title("No recent documents");
            row.set_subtitle("Open a PDF and it will appear here");
            row.set_activatable(false);
            group.add(&row);
        } else {
            for path in recent {
                let row = adw::ActionRow::new();
                let path_buf = PathBuf::from(&path);
                row.set_title(&self.title_for(&path_buf));
                row.set_subtitle(&path);
                let open_button = gtk::Button::with_label("Open");
                open_button.set_valign(gtk::Align::Center);
                let weak = Rc::downgrade(self);
                let window_clone = window.clone();
                let path_clone = path_buf.clone();
                open_button.connect_clicked(move |_| {
                    if let Some(viewer) = weak.upgrade() {
                        window_clone.close();
                        viewer.open_document(path_clone.clone());
                    }
                });
                row.add_suffix(&open_button);
                group.add(&row);
            }
        }
        page.add(&group);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&page));
        window.set_content(Some(&toolbar));
        window.present();
    }

    fn show_settings(self: &Rc<Self>) {
        let window = adw::Window::builder()
            .title("Columba Settings")
            .transient_for(&self.window)
            .modal(true)
            .default_width(540)
            .default_height(360)
            .build();
        let header = adw::HeaderBar::new();
        let page = adw::PreferencesPage::new();
        let reading_group = adw::PreferencesGroup::new();
        reading_group.set_title("Reading");

        let remember_row = adw::SwitchRow::new();
        remember_row.set_title("Remember last read page");
        remember_row.set_subtitle("Restore the last page when reopening a PDF");
        remember_row.set_active(self.settings.borrow().remember_position);
        reading_group.add(&remember_row);
        let weak = Rc::downgrade(self);
        remember_row.connect_active_notify(move |row| {
            if let Some(viewer) = weak.upgrade() {
                viewer.settings.borrow_mut().remember_position = row.is_active();
                viewer.settings.borrow().save();
            }
        });

        let wrap_row = adw::SwitchRow::new();
        wrap_row.set_title("Wrap search around document");
        wrap_row.set_subtitle("Continue searching from the beginning after the last page");
        wrap_row.set_active(self.settings.borrow().search_wrap);
        reading_group.add(&wrap_row);
        let weak = Rc::downgrade(self);
        wrap_row.connect_active_notify(move |row| {
            if let Some(viewer) = weak.upgrade() {
                viewer.settings.borrow_mut().search_wrap = row.is_active();
                viewer.settings.borrow().save();
            }
        });

        page.add(&reading_group);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&page));
        window.set_content(Some(&toolbar));
        window.present();
    }

    fn show_help(&self) {
        let window = adw::Window::builder()
            .title("Columba Help")
            .transient_for(&self.window)
            .modal(true)
            .default_width(760)
            .default_height(760)
            .build();
        let header = adw::HeaderBar::new();
        let close = gtk::Button::with_label("Close");
        header.pack_end(&close);
        let text_view = gtk::TextView::new();
        text_view.set_editable(false);
        text_view.set_cursor_visible(false);
        text_view.set_wrap_mode(gtk::WrapMode::WordChar);
        text_view.set_top_margin(18);
        text_view.set_bottom_margin(18);
        text_view.set_left_margin(24);
        text_view.set_right_margin(24);
        text_view
            .buffer()
            .set_text(include_str!("../docs/USER_GUIDE.md"));
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&text_view));
        scrolled.set_vexpand(true);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scrolled));
        window.set_content(Some(&toolbar));
        window.present();
        let window_clone = window.clone();
        close.connect_clicked(move |_| window_clone.close());
    }

    fn show_about(&self) {
        let dialog = gtk::AboutDialog::builder()
            .transient_for(&self.window)
            .modal(true)
            .program_name("Columba")
            .version(env!("CARGO_PKG_VERSION"))
            .comments("Native PDF document viewer for Sirius OS")
            .logo_icon_name("org.siriusos.Columba")
            .website("https://github.com/jonathonp3/sirius-os-document-viewer")
            .license_type(gtk::License::MitX11)
            .build();
        dialog.present();
    }

    fn toggle_fullscreen(self: &Rc<Self>) {
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }
}

#[cfg(test)]
mod theme_overlay_tests {
    use super::{bundled_theme, find_theme_directory_overlay_in};
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "columba-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn bundled_overlays_cover_supported_themes() {
        for theme in [
            "Sweet",
            "Sweet-Ambar",
            "Sweet-Ambar-Blue",
            "Sweet-Ambar-Blue-Dark",
            "Sweet-Dark",
            "Sweet-mars",
            "Space-dark",
        ] {
            assert!(bundled_theme(theme, true).is_some(), "{theme} dark");
        }
        assert!(bundled_theme("Sweet", false).is_some());
        assert!(bundled_theme("Space-dark", false).is_some());
        assert!(bundled_theme("Not-A-Theme", true).is_none());
    }

    #[test]
    fn theme_directory_overlay_prefers_requested_mode() {
        let root = temp_dir("overlays");
        let overlay_dir = root.join("themes/Sweet-Test/libadwaita");
        std::fs::create_dir_all(&overlay_dir).unwrap();
        let dark = overlay_dir.join("dark.css");
        let light = overlay_dir.join("light.css");
        std::fs::write(&dark, "/* dark */").unwrap();
        std::fs::write(&light, "/* light */").unwrap();
        let theme_dirs = vec![root.join("themes")];

        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", true),
            Some(dark.clone())
        );
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(light)
        );
        std::fs::remove_file(overlay_dir.join("light.css")).unwrap();
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(dark)
        );
        assert!(find_theme_directory_overlay_in(&theme_dirs, "../Sweet-Test", false).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
