//! Native menu-bar icon (NSStatusItem + NSMenu; no web view).
//!
//! Reopening the app while it runs opens the dashboard too, even when the
//! menu-bar icon is hidden (`menu_bar.show_icon = false`).
//!
//! Positioning: AppKit provides no explicit status-item index API, so ordering
//! works through `NSStatusItem.autosaveName` (`"WrappedStatusItem"`) and its
//! `NSUserDefaults` entry (`"NSStatusItem Preferred Position WrappedStatusItem"`,
//! measured in points from the right edge of the menu bar; larger values sort
//! further left). On first run Wrapped seeds a large offset once so it prefers
//! the leftmost status-icon slot, never overwriting an existing value or a
//! manual ⌘-drag by the user. Because `NSStatusBar::removeStatusItem:` clears
//! that key in `NSUserDefaults`, hiding the icon snapshots and restores the
//! saved preferred position around removal.
//!
//! Menu: status line, Open Dashboard…, Settings… (Finish Setup… until the
//! first-launch checklist is done), Pause for 1 hour / until tomorrow /
//! indefinitely, Resume, Open data folder, Quit. One main-thread-only Objective-C class is
//! the app delegate (to flush on termination), the menu delegate (to refresh
//! the status line when the menu opens) and the target of every menu item.

use std::cell::RefCell;
use std::path::PathBuf;

use chrono::{Local, TimeZone};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSBitmapImageRep, NSImage, NSMenu, NSMenuDelegate,
    NSMenuItem, NSStatusBar, NSStatusItem, NSWorkspace,
};
use objc2_foundation::{
    NSData, NSNotification, NSObject, NSObjectProtocol, NSSize, NSString, NSURL, NSUserDefaults,
};
use wrapped_core::{Clock, Pause, SystemClock};

use super::{log, with_state};

/// `NSVariableStatusItemLength` lets AppKit size the button to our 22x18 pt
/// template mark with standard menu-bar padding instead of squeezing a wide W.
const VARIABLE_LENGTH: f64 = -1.0;

const MENU_BAR_ICON_1X: &[u8] = include_bytes!("../../../assets/macos/menubar-template.png");
const MENU_BAR_ICON_2X: &[u8] = include_bytes!("../../../assets/macos/menubar-template@2x.png");
const MENU_BAR_ICON_SIZE: NSSize = NSSize::new(22.0, 18.0);

/// Stable `NSStatusItem.autosaveName` so macOS persists positioning across
/// application and system restarts.
const AUTOSAVE_NAME: &str = "WrappedStatusItem";
const PREFERRED_POSITION_KEY: &str = "NSStatusItem Preferred Position WrappedStatusItem";
const POSITION_SEEDED_KEY: &str = "WrappedStatusItemPositionSeeded";
/// Distance-from-right sort key seeded once on first launch so AppKit places
/// Wrapped at the leftmost status-item slot by default while packing items
/// contiguously. Any manual ⌘-drag overwrites the key and is preserved.
const LEFTMOST_PREFERRED_POSITION: f64 = 10_000.0;

struct StatusWidgets {
    status_item: Retained<NSStatusItem>,
    status_line: Retained<NSMenuItem>,
    resume_item: Retained<NSMenuItem>,
    settings_item: Retained<NSMenuItem>,
    shown_paused: Option<bool>,
    shown_setup: Option<bool>,
}

pub struct Ivars {
    data_dir: PathBuf,
    db: PathBuf,
    widgets: RefCell<Option<StatusWidgets>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; Delegate has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WrappedCollectorDelegate"]
    #[ivars = Ivars]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// Quit menu, SIGTERM/SIGINT (via terminate:) and logout all land here.
        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _n: &NSNotification) {
            autoreleasepool(|_| super::shutdown());
        }

        /// Opening Wrapped.app while it is already running (Spotlight, Finder,
        /// `open`) opens the dashboard. A fresh launch gets no such call, so a
        /// launch at login or the relaunch after an install stays silent.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            autoreleasepool(|_| {
                log("app reopened: opening the dashboard");
                if let Err(e) = super::open_dashboard(&self.ivars().db) {
                    log(&format!("reopen: Open Dashboard: {e}"));
                }
            });
            false // nothing else to do (no windows to bring back)
        }
    }

    unsafe impl NSMenuDelegate for Delegate {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            autoreleasepool(|_| self.refresh());
        }
    }

    impl Delegate {
        #[unsafe(method(pauseHour:))]
        fn pause_hour(&self, _sender: Option<&AnyObject>) {
            self.set_pause(Pause::for_one_hour, "Pause for 1 hour");
        }

        #[unsafe(method(pauseTomorrow:))]
        fn pause_tomorrow(&self, _sender: Option<&AnyObject>) {
            self.set_pause(Pause::until_tomorrow, "Pause until tomorrow");
        }

        #[unsafe(method(pauseIndefinitely:))]
        fn pause_indefinitely(&self, _sender: Option<&AnyObject>) {
            self.set_pause(|_| Pause::Indefinite, "Pause indefinitely");
        }

        #[unsafe(method(resume:))]
        fn resume(&self, _sender: Option<&AnyObject>) {
            self.set_pause(|_| Pause::Off, "Resume");
        }

        #[unsafe(method(openDashboard:))]
        fn open_dashboard(&self, _sender: Option<&AnyObject>) {
            if let Err(e) = super::open_dashboard(&self.ivars().db) {
                log(&format!("tray: Open Dashboard: {e}"));
            }
        }

        /// "Settings…": the dashboard with the Settings window open (or, until
        /// the first-launch checklist is done, the checklist). The dashboard
        /// finds `open-settings` next to the database when it starts or gains focus.
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            let in_setup = with_state(|st| st.engine.is_setup_mode()).unwrap_or(false);
            let db = &self.ivars().db;
            if !in_setup {
                let flag = wrapped_core::ctl::open_settings_flag(db);
                if let Some(dir) = flag.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&flag, "1");
            }
            if let Err(e) = super::open_dashboard(db) {
                log(&format!("tray: Settings: {e}"));
            }
        }

        #[unsafe(method(openDataFolder:))]
        fn open_data_folder(&self, _sender: Option<&AnyObject>) {
            autoreleasepool(|_| {
                let path = NSString::from_str(&self.ivars().data_dir.to_string_lossy());
                let url = NSURL::fileURLWithPath(&path);
                NSWorkspace::sharedWorkspace().openURL(&url);
            });
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: Option<&AnyObject>) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
    }
);

thread_local! {
    static TRAY: RefCell<Option<Retained<Delegate>>> = const { RefCell::new(None) };
}

impl Delegate {
    pub fn new(mtm: MainThreadMarker, data_dir: PathBuf, db: PathBuf) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            data_dir,
            db,
            widgets: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_pause(&self, make: impl FnOnce(wrapped_core::Timestamp) -> Pause, label: &str) {
        autoreleasepool(|_| {
            with_state(|st| {
                let pause = make(SystemClock.now());
                st.measured(label, |e| e.set_pause(pause).map(|()| None));
                if st.debug {
                    log(&format!("tray: {label}"));
                }
            });
            self.refresh();
        });
    }

    /// Sync menu-bar icon visibility, status line, Resume availability and icon
    /// from the engine.
    fn refresh(&self) {
        let Some((paused, p, setup, show_icon)) = with_state(|st| {
            let s = st.engine.settings();
            (
                st.engine.is_paused(),
                s.pause,
                st.engine.is_setup_mode(),
                s.show_menu_bar_icon,
            )
        }) else {
            return;
        };
        let iv = self.ivars();
        if !show_icon {
            let removed = iv.widgets.borrow_mut().take();
            if let Some(w) = removed {
                let defaults = NSUserDefaults::standardUserDefaults();
                preserve_preferred_position_across(&defaults, || {
                    NSStatusBar::systemStatusBar().removeStatusItem(&w.status_item);
                });
            }
            return;
        }
        if iv.widgets.borrow().is_none() {
            let built = build_widgets(self, self.mtm());
            *iv.widgets.borrow_mut() = Some(built);
        }
        let (status_item, status_line, resume_item, settings_item, update_setup, update_paused) = {
            let mut guard = iv.widgets.borrow_mut();
            let Some(w) = guard.as_mut() else {
                return;
            };
            let update_setup = w.shown_setup != Some(setup);
            if update_setup {
                w.shown_setup = Some(setup);
            }
            let update_paused = w.shown_paused != Some(paused);
            if update_paused {
                w.shown_paused = Some(paused);
            }
            (
                w.status_item.clone(),
                w.status_line.clone(),
                w.resume_item.clone(),
                w.settings_item.clone(),
                update_setup,
                update_paused,
            )
        };
        let text = if setup {
            "Wrapped: finish setup to start recording".to_string()
        } else {
            status_text(paused, p)
        };
        status_line.setTitle(&NSString::from_str(&text));
        if update_setup {
            settings_item.setTitle(&NSString::from_str(if setup {
                "Finish Setup…"
            } else {
                "Settings…"
            }));
        }
        resume_item.setEnabled(paused);
        if update_paused {
            set_icon(&status_item, paused, self.mtm());
        }
    }
}

fn status_text(paused: bool, p: Pause) -> String {
    if !paused {
        return "Wrapped: tracking".into();
    }
    match p {
        Pause::Until(ms) => match Local.timestamp_millis_opt(ms).single() {
            Some(t) => {
                let today = Local::now().date_naive();
                let day = if t.date_naive() == today {
                    String::new()
                } else if Some(t.date_naive()) == today.succ_opt() {
                    "tomorrow ".into()
                } else {
                    t.format("%Y-%m-%d ").to_string()
                };
                format!("Wrapped: paused until {day}{}", t.format("%H:%M"))
            }
            None => "Wrapped: paused".into(),
        },
        _ => "Wrapped: paused indefinitely".into(),
    }
}

fn menu_bar_image(paused: bool) -> Option<Retained<NSImage>> {
    let img = NSImage::initWithSize(NSImage::alloc(), MENU_BAR_ICON_SIZE);
    let mut loaded = 0usize;
    for bytes in [MENU_BAR_ICON_1X, MENU_BAR_ICON_2X] {
        let data = NSData::with_bytes(bytes);
        if let Some(rep) = NSBitmapImageRep::imageRepWithData(&data) {
            rep.setSize(MENU_BAR_ICON_SIZE);
            img.addRepresentation(&rep);
            loaded += 1;
        }
    }
    if loaded == 0 {
        return None;
    }
    img.setTemplate(true);
    let desc = NSString::from_str(if paused {
        "Wrapped (paused)"
    } else {
        "Wrapped"
    });
    img.setAccessibilityDescription(Some(&desc));
    Some(img)
}

fn set_icon(item: &NSStatusItem, paused: bool, mtm: MainThreadMarker) {
    let Some(button) = item.button(mtm) else {
        return;
    };
    button.setAppearsDisabled(paused);
    match menu_bar_image(paused) {
        Some(img) => {
            button.setTitle(&NSString::from_str(""));
            button.setImage(Some(&img));
        }
        None => {
            button.setImage(None);
            button.setTitle(&NSString::from_str(if paused { "W‖" } else { "W" }));
        }
    }
}

fn item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<Sel>,
    key: &str,
    target: &Delegate,
) -> Retained<NSMenuItem> {
    let it = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    };
    if action.is_some() {
        unsafe { it.setTarget(Some(target)) };
    }
    it
}

fn seed_preferred_position_once(defaults: &NSUserDefaults) {
    let seeded_key = NSString::from_str(POSITION_SEEDED_KEY);
    if !defaults.boolForKey(&seeded_key) {
        let pos_key = NSString::from_str(PREFERRED_POSITION_KEY);
        if defaults.objectForKey(&pos_key).is_none() {
            defaults.setDouble_forKey(LEFTMOST_PREFERRED_POSITION, &pos_key);
        }
        defaults.setBool_forKey(true, &seeded_key);
    }
}

fn preserve_preferred_position_across(defaults: &NSUserDefaults, remove: impl FnOnce()) {
    let pos_key = NSString::from_str(PREFERRED_POSITION_KEY);
    let saved = defaults.objectForKey(&pos_key);
    remove();
    if let Some(pos) = saved {
        unsafe { defaults.setObject_forKey(Some(&pos), &pos_key) };
    }
}

fn build_widgets(delegate: &Delegate, mtm: MainThreadMarker) -> StatusWidgets {
    seed_preferred_position_once(&NSUserDefaults::standardUserDefaults());
    let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(VARIABLE_LENGTH);
    status_item.setAutosaveName(Some(&NSString::from_str(AUTOSAVE_NAME)));
    status_item.setVisible(true);

    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));

    let status_line = item(mtm, "Wrapped: tracking", None, "", delegate);
    status_line.setEnabled(false);
    menu.addItem(&status_line);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(
        mtm,
        "Open Dashboard…",
        Some(sel!(openDashboard:)),
        "d",
        delegate,
    ));
    let settings_item = item(mtm, "Settings…", Some(sel!(openSettings:)), ",", delegate);
    menu.addItem(&settings_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(
        mtm,
        "Pause for 1 Hour",
        Some(sel!(pauseHour:)),
        "",
        delegate,
    ));
    menu.addItem(&item(
        mtm,
        "Pause Until Tomorrow",
        Some(sel!(pauseTomorrow:)),
        "",
        delegate,
    ));
    menu.addItem(&item(
        mtm,
        "Pause Indefinitely",
        Some(sel!(pauseIndefinitely:)),
        "",
        delegate,
    ));
    let resume_item = item(mtm, "Resume", Some(sel!(resume:)), "", delegate);
    menu.addItem(&resume_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(
        mtm,
        "Open Data Folder",
        Some(sel!(openDataFolder:)),
        "",
        delegate,
    ));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(mtm, "Quit Wrapped", Some(sel!(quit:)), "q", delegate));
    status_item.setMenu(Some(&menu));

    StatusWidgets {
        status_item,
        status_line,
        resume_item,
        settings_item,
        shown_paused: None,
        shown_setup: None,
    }
}

/// Register the tray delegate and create the status item if enabled in settings.
pub fn install(delegate: &Retained<Delegate>, _mtm: MainThreadMarker) {
    TRAY.with(|t| *t.borrow_mut() = Some(delegate.clone()));
    delegate.refresh();
}

/// Refresh after a tick or settings change (visibility or timed pause may have changed).
pub fn refresh() {
    let d = TRAY.with(|t| t.borrow().clone());
    if let Some(d) = d {
        autoreleasepool(|_| d.refresh());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_position_seeds_leftmost_once_and_preserves_manual_move_across_hide() {
        let suite_name = format!(
            "io.github.peaperfish.wrapped.tray-test-{}",
            std::process::id()
        );
        let ns_suite = NSString::from_str(&suite_name);
        let defaults =
            NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&ns_suite)).unwrap();
        defaults.removePersistentDomainForName(&ns_suite);

        let pos_key = NSString::from_str(PREFERRED_POSITION_KEY);

        // First run: seeds the leftmost preferred position once.
        seed_preferred_position_once(&defaults);
        assert_eq!(defaults.doubleForKey(&pos_key), LEFTMOST_PREFERRED_POSITION);

        // User manually Cmd-drags the icon to offset 320 pt from the right edge.
        defaults.setDouble_forKey(320.0, &pos_key);
        // Next launch: must not overwrite the user's manual position.
        seed_preferred_position_once(&defaults);
        assert_eq!(defaults.doubleForKey(&pos_key), 320.0);

        // Hiding the icon (where AppKit's removeStatusItem: clears the key) restores it.
        preserve_preferred_position_across(&defaults, || {
            defaults.removeObjectForKey(&pos_key);
        });
        assert_eq!(defaults.doubleForKey(&pos_key), 320.0);

        defaults.removePersistentDomainForName(&ns_suite);
    }

    #[test]
    fn menu_bar_template_image_loads_1x_and_2x_reps_for_light_and_dark_appearances() {
        let active = menu_bar_image(false).expect("active menu bar template image should load");
        assert!(active.isTemplate());
        assert_eq!(active.size(), MENU_BAR_ICON_SIZE);
        assert_eq!(
            active
                .accessibilityDescription()
                .map(|s| s.to_string())
                .as_deref(),
            Some("Wrapped")
        );
        let reps = active.representations();
        assert_eq!(reps.len(), 2);
        let dims: Vec<(isize, isize)> = reps
            .iter()
            .map(|r| (r.pixelsWide(), r.pixelsHigh()))
            .collect();
        assert_eq!(dims, vec![(22, 18), (44, 36)]);

        let paused = menu_bar_image(true).expect("paused menu bar template image should load");
        assert!(paused.isTemplate());
        assert_eq!(
            paused
                .accessibilityDescription()
                .map(|s| s.to_string())
                .as_deref(),
            Some("Wrapped (paused)")
        );
    }
}
