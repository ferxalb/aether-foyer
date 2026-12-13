use super::*;

/// Installs the menu bar once the first frame is on screen. Building the native menu bar costs
/// about 100 ms inside AppKit (measured with Time Profiler, independent of the Services item),
/// and nothing needs it before the window is visible: every shortcut is a GPUI key binding.
/// Callbacks registered here run before the *next* frame is drawn, so the inner one runs after
/// the first frame has been presented.
pub(super) fn install_menus_after_first_frame(window: &mut Window) {
    window.on_next_frame(|window, _| {
        window.on_next_frame(|_, cx| {
            install_menus(cx);
            crate::startup::mark("menus installed (deferred)");
        })
    });
}

/// Installs the native application menu bar. GPUI only creates a main menu on
/// macOS when the app asks for one: without it the bar keeps showing the
/// previously active app and Cmd+Q does nothing.
pub(super) fn install_menus(cx: &mut App) {
    use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
    use gpui_kit::{Menu, MenuItem, OsAction, SystemMenuType};
    cx.on_action(|_: &Quit, cx| {
        // Quit goes through the workspace so running sessions can be confirmed first. A key
        // binding delivers this action while its window is still dispatching the keystroke, and
        // updating that window from here would fail (silently quitting without asking), so the
        // request runs once the dispatch is over. The menu path is deferred the same way.
        cx.defer(|cx| {
            let mut asked = false;
            for handle in cx.windows() {
                handle
                    .update(cx, |_, window, cx| {
                        if let Some(entity) = window.root::<Workspace>().flatten() {
                            entity.update(cx, |t, cx| t.request_quit(window, cx));
                            asked = true;
                        }
                    })
                    .ok();
            }
            if !asked {
                cx.quit();
            }
        });
    });
    cx.set_menus([
        Menu::new("AETHER Foyer").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit AETHER Foyer", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette", TogglePalette),
            MenuItem::action("New Project", NewProject),
            MenuItem::action("Open Folder…", OpenFolder),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
        ]),
        Menu::new("Session").items([
            MenuItem::action("New Shell", NewTerminal),
            MenuItem::action("Close Session", CloseTerminal),
            MenuItem::separator(),
            MenuItem::action("Switch Session…", SwitchSession),
            MenuItem::action("Next Session", NextTab),
            MenuItem::action("Previous Session", PrevTab),
            MenuItem::action("Move Session Left", MoveTabLeft),
            MenuItem::action("Move Session Right", MoveTabRight),
            MenuItem::separator(),
            MenuItem::action("Toggle Session Inspector", ToggleInspector),
        ]),
        Menu::new("Pane").items([
            MenuItem::action("Split Right", SplitRight),
            MenuItem::action("Split Down", SplitDown),
            MenuItem::separator(),
            MenuItem::action("Next Pane", NextPane),
            MenuItem::action("Previous Pane", PrevPane),
            MenuItem::action("Maximize Pane", ToggleZoomPane),
            MenuItem::action("Close Pane", ClosePane),
            MenuItem::separator(),
            MenuItem::action("Find in Terminal…", FindInTerminal),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
    ]);
}
