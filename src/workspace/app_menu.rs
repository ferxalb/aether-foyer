use super::*;

/// Installs the native application menu bar. GPUI only creates a main menu on
/// macOS when the app asks for one: without it the bar keeps showing the
/// previously active app and Cmd+Q does nothing.
pub(super) fn install_menus(cx: &mut App) {
    use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
    use gpui_kit::{Menu, MenuItem, OsAction, SystemMenuType};
    cx.on_action(|_: &Quit, cx| {
        // Quit goes through the workspace so running sessions can be confirmed first.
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
