//! Embedded Hugeicons core-free-icons 4.4.0 (MIT).
use gpui_kit::{AssetSource, Result, SharedString, Svg, svg};
use std::borrow::Cow;
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HugeIcon {
    Anthropic,
    Antigravity,
    ArrowBigUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowRightToLine,
    ArrowUp,
    BellRing,
    Bot,
    Check,
    Claude,
    ClaudeCode,
    Codex,
    ChartBar,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    Command,
    Copy,
    CornerDownLeft,
    Delete,
    Ellipsis,
    ExternalLink,
    Folder,
    FolderOpen,
    FolderPlus,
    Info,
    Keyboard,
    Minus,
    Monitor,
    Moon,
    OpenAi,
    Option,
    Palette,
    PanelLeft,
    PanelRight,
    Pencil,
    Plus,
    RefreshCw,
    Search,
    Settings,
    SlidersHorizontal,
    Sparkles,
    Square,
    SquareTerminal,
    Sun,
    Trash2,
    Users,
    X,
}
pub fn hugeicon(icon: HugeIcon) -> Svg {
    svg().path(match icon {
        HugeIcon::Anthropic
        | HugeIcon::Antigravity
        | HugeIcon::Claude
        | HugeIcon::ClaudeCode
        | HugeIcon::Codex
        | HugeIcon::OpenAi => {
            format!("icons/brands/{icon:?}.svg")
        }
        _ => format!("icons/hugeicons/{icon:?}.svg"),
    })
}
/// Icon sized and colored for the active theme. Multicolor brand marks (Antigravity)
/// are drawn as images with their original colors; every other icon is a tinted mask.
pub fn icon_element(
    icon: HugeIcon,
    size: gpui_kit::Pixels,
    mode: crate::ui::theme::ThemeMode,
    fallback: gpui_kit::Rgba,
) -> gpui_kit::AnyElement {
    use gpui_kit::{IntoElement, Styled};
    match icon {
        HugeIcon::Antigravity => gpui_kit::img("icons/brands/Antigravity.svg")
            .size(size)
            .flex_none()
            .into_any_element(),
        _ => hugeicon(icon)
            .size(size)
            .flex_none()
            .text_color(icon_color(icon, mode, fallback))
            .into_any_element(),
    }
}
/// Brand colors use the active theme because GPUI renders SVGs as tinted masks.
pub fn icon_color(
    icon: HugeIcon,
    mode: crate::ui::theme::ThemeMode,
    fallback: gpui_kit::Rgba,
) -> gpui_kit::Rgba {
    match icon {
        HugeIcon::Claude | HugeIcon::ClaudeCode => gpui_kit::rgb(0xd97757),
        HugeIcon::Codex => match mode {
            crate::ui::theme::ThemeMode::Light => gpui_kit::rgb(0x111111),
            crate::ui::theme::ThemeMode::Dark => gpui_kit::rgb(0xffffff),
        },
        _ => fallback,
    }
}
pub struct HugeiconsAssets;
impl AssetSource for HugeiconsAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(match path {
            "brand/foyer.png" => Some(include_bytes!("../assets/brand/foyer.png") as &'static [u8]),
            "icons/brands/Anthropic.svg" => {
                Some(include_bytes!("../assets/icons/brands/Anthropic.svg") as &'static [u8])
            }
            "icons/brands/Antigravity.svg" => {
                Some(include_bytes!("../assets/icons/brands/Antigravity.svg") as &'static [u8])
            }
            "icons/brands/Codex.svg" => {
                Some(include_bytes!("../assets/icons/brands/Codex.svg") as &'static [u8])
            }
            "icons/brands/ClaudeCode.svg" => {
                Some(include_bytes!("../assets/icons/brands/ClaudeCode.svg") as &'static [u8])
            }
            "icons/brands/OpenAi.svg" => {
                Some(include_bytes!("../assets/icons/brands/OpenAi.svg") as &'static [u8])
            }
            "icons/brands/Claude.svg" => {
                Some(include_bytes!("../assets/icons/brands/Claude.svg") as &'static [u8])
            }
            "icons/hugeicons/ArrowBigUp.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ArrowBigUp.svg") as &'static [u8])
            }
            "icons/hugeicons/ArrowDown.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ArrowDown.svg") as &'static [u8])
            }
            "icons/hugeicons/ArrowLeft.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ArrowLeft.svg") as &'static [u8])
            }
            "icons/hugeicons/ArrowRight.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ArrowRight.svg") as &'static [u8])
            }
            "icons/hugeicons/ArrowRightToLine.svg" => Some(include_bytes!(
                "../assets/icons/hugeicons/ArrowRightToLine.svg"
            ) as &'static [u8]),
            "icons/hugeicons/ArrowUp.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ArrowUp.svg") as &'static [u8])
            }
            "icons/hugeicons/BellRing.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/BellRing.svg") as &'static [u8])
            }
            "icons/hugeicons/Bot.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Bot.svg") as &'static [u8])
            }
            "icons/hugeicons/Check.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Check.svg") as &'static [u8])
            }
            "icons/hugeicons/ChartBar.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ChartBar.svg") as &'static [u8])
            }
            "icons/hugeicons/RefreshCw.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/RefreshCw.svg") as &'static [u8])
            }
            "icons/hugeicons/ChevronDown.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ChevronDown.svg") as &'static [u8])
            }
            "icons/hugeicons/ChevronLeft.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ChevronLeft.svg") as &'static [u8])
            }
            "icons/hugeicons/ChevronRight.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ChevronRight.svg") as &'static [u8])
            }
            "icons/hugeicons/ChevronUp.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ChevronUp.svg") as &'static [u8])
            }
            "icons/hugeicons/Command.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Command.svg") as &'static [u8])
            }
            "icons/hugeicons/Copy.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Copy.svg") as &'static [u8])
            }
            "icons/hugeicons/CornerDownLeft.svg" => Some(include_bytes!(
                "../assets/icons/hugeicons/CornerDownLeft.svg"
            ) as &'static [u8]),
            "icons/hugeicons/Delete.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Delete.svg") as &'static [u8])
            }
            "icons/hugeicons/Ellipsis.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Ellipsis.svg") as &'static [u8])
            }
            "icons/hugeicons/ExternalLink.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/ExternalLink.svg") as &'static [u8])
            }
            "icons/hugeicons/Folder.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Folder.svg") as &'static [u8])
            }
            "icons/hugeicons/FolderOpen.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/FolderOpen.svg") as &'static [u8])
            }
            "icons/hugeicons/FolderPlus.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/FolderPlus.svg") as &'static [u8])
            }
            "icons/hugeicons/Info.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Info.svg") as &'static [u8])
            }
            "icons/hugeicons/Keyboard.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Keyboard.svg") as &'static [u8])
            }
            "icons/hugeicons/Minus.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Minus.svg") as &'static [u8])
            }
            "icons/hugeicons/Monitor.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Monitor.svg") as &'static [u8])
            }
            "icons/hugeicons/Moon.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Moon.svg") as &'static [u8])
            }
            "icons/hugeicons/Option.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Option.svg") as &'static [u8])
            }
            "icons/hugeicons/Palette.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Palette.svg") as &'static [u8])
            }
            "icons/hugeicons/PanelLeft.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/PanelLeft.svg") as &'static [u8])
            }
            "icons/hugeicons/PanelRight.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/PanelRight.svg") as &'static [u8])
            }
            "icons/hugeicons/Pencil.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Pencil.svg") as &'static [u8])
            }
            "icons/hugeicons/Plus.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Plus.svg") as &'static [u8])
            }
            "icons/hugeicons/Search.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Search.svg") as &'static [u8])
            }
            "icons/hugeicons/Settings.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Settings.svg") as &'static [u8])
            }
            "icons/hugeicons/SlidersHorizontal.svg" => Some(include_bytes!(
                "../assets/icons/hugeicons/SlidersHorizontal.svg"
            ) as &'static [u8]),
            "icons/hugeicons/Sparkles.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Sparkles.svg") as &'static [u8])
            }
            "icons/hugeicons/Square.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Square.svg") as &'static [u8])
            }
            "icons/hugeicons/SquareTerminal.svg" => Some(include_bytes!(
                "../assets/icons/hugeicons/SquareTerminal.svg"
            ) as &'static [u8]),
            "icons/hugeicons/Sun.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Sun.svg") as &'static [u8])
            }
            "icons/hugeicons/Trash2.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Trash2.svg") as &'static [u8])
            }
            "icons/hugeicons/Users.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/Users.svg") as &'static [u8])
            }
            "icons/hugeicons/X.svg" => {
                Some(include_bytes!("../assets/icons/hugeicons/X.svg") as &'static [u8])
            }
            _ => None,
        }
        .map(Cow::Borrowed))
    }
    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
