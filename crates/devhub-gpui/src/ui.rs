use devhub_core::{GitState, ProjectType};
use devhub_gpui::{ScanState, Theme, MONO_FONT};
use gpui::prelude::*;
use gpui::*;
use gpui_component::IconName;

use crate::app::WindowCommand;
use crate::platform::toggle_window_zoom;

pub(crate) fn window_control(
    id: &'static str,
    glyph: &'static str,
    command: WindowCommand,
    window_active: bool,
    theme: Theme,
) -> impl IntoElement {
    let area = match command {
        WindowCommand::Minimize => WindowControlArea::Min,
        WindowCommand::Maximize => WindowControlArea::Max,
        WindowCommand::Close => WindowControlArea::Close,
    };
    let is_close = matches!(command, WindowCommand::Close);

    div()
        .id(id)
        .w(px(42.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(area)
        .font_family("Segoe UI Symbol")
        .text_size(px(if is_close { 16.0 } else { 12.0 }))
        .text_color(if window_active {
            theme.text
        } else {
            theme.text_muted
        })
        .hover(move |style| {
            if is_close {
                style.bg(theme.close_hover).text_color(theme.text)
            } else {
                style.bg(theme.surface_hover).text_color(theme.text)
            }
        })
        .active(move |style| {
            if is_close {
                style.bg(theme.close_hover.opacity(0.8))
            } else {
                style.bg(theme.surface_selected)
            }
        })
        .child(glyph)
        .on_click(move |_, window, _| match command {
            WindowCommand::Minimize => window.minimize_window(),
            WindowCommand::Maximize => toggle_window_zoom(window),
            WindowCommand::Close => window.remove_window(),
        })
}

pub(crate) fn message_panel(
    title: &'static str,
    message: impl Into<SharedString>,
    color: Hsla,
    theme: Theme,
) -> Div {
    div()
        .m_2()
        .pl_2()
        .py_1()
        .border_l_1()
        .border_color(color)
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(10.0))
                .text_color(color)
                .child(title),
        )
        .child(
            div()
                .mt_1()
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .child(message.into()),
        )
}

pub(crate) fn workbench_message(message: impl Into<SharedString>, color: Hsla) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(MONO_FONT)
        .text_size(px(11.0))
        .text_color(color)
        .child(message.into())
        .into_any_element()
}

pub(crate) fn section_label(label: &'static str, theme: Theme) -> Div {
    div()
        .font_family(MONO_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(10.0))
        .text_color(theme.text_disabled)
        .child(label)
}

pub(crate) fn scan_status(state: &ScanState, root: &std::path::Path) -> String {
    match state {
        ScanState::Idle => "Cached projects; explicit scan required.".to_string(),
        ScanState::Scanning => format!("Scanning {}...", root.display()),
        ScanState::Loaded { count } => format!("Loaded {count} project(s)."),
        ScanState::Empty => "Scan completed with no projects.".to_string(),
        ScanState::Error(_) => "Scan failed. Review the message above.".to_string(),
    }
}

pub(crate) fn scan_state_color(theme: Theme, state: &ScanState) -> Hsla {
    match state {
        ScanState::Idle => theme.text_disabled,
        ScanState::Scanning => theme.warning,
        ScanState::Loaded { .. } => theme.success,
        ScanState::Empty => theme.text_muted,
        ScanState::Error(_) => theme.error,
    }
}

pub(crate) fn project_type_color(theme: Theme, project_type: ProjectType) -> Hsla {
    match project_type {
        ProjectType::Rust => theme.warning,
        ProjectType::Node => theme.success,
        ProjectType::Go => theme.accent,
        ProjectType::Python => theme.focus,
        ProjectType::Assembly => theme.text,
        _ => theme.text_muted,
    }
}

/// A small square-cornered label: tinted fill, thin border and text in `color`.
pub(crate) fn badge(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .h(px(15.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.12))
        .font_family(MONO_FONT)
        .text_size(px(9.0))
        .text_color(color)
        .child(text.into())
}

/// Git badges for a project row: `!` for a conflict, an unfinished merge or
/// rebase or a git error, `@` for a detached HEAD, `~N` changed files, `↑N`
/// ahead, `↓N` behind. Nothing for a clean repository in sync.
pub(crate) fn git_state_cell(theme: Theme, state: Option<&GitState>) -> AnyElement {
    let mut cell = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(3.0));
    let Some(state) = state else {
        return cell.into_any_element();
    };
    if state.error.is_some() || state.conflicted > 0 || state.operation.is_some() {
        cell = cell.child(badge("!", theme.error));
    }
    if state.detached {
        cell = cell.child(badge("@", theme.text_muted));
    }
    if state.changed > 0 {
        cell = cell.child(badge(format!("~{}", state.changed), theme.warning));
    }
    if state.ahead > 0 {
        cell = cell.child(badge(format!("↑{}", state.ahead), theme.accent));
    }
    if state.behind > 0 {
        cell = cell.child(badge(format!("↓{}", state.behind), theme.text_muted));
    }
    cell.into_any_element()
}

/// The badges at the end of a project row: git state, ×N copies when the
/// repository has several, and the type. The type badge has a fixed width, so
/// the type column lines up while the other badges sit close beside it.
pub(crate) fn project_badges(
    theme: Theme,
    state: Option<&GitState>,
    copy_count: usize,
    project_type: ProjectType,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(3.0))
        .child(git_state_cell(theme, state))
        .when(copy_count > 1, |row| {
            row.child(badge(format!("×{copy_count}"), theme.text_muted))
        })
        .child(
            badge(
                project_type.label(),
                project_type_color(theme, project_type),
            )
            .w(px(48.0))
            .justify_center(),
        )
}

/// Compact age for list columns: `now`, `5m`, `3h`, `4d`, `6w`, `5mo`, `2y`.
pub(crate) fn short_age(timestamp: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(timestamp);
    let elapsed = now.saturating_sub(timestamp);
    match elapsed {
        0..=59 => "now".into(),
        60..=3_599 => format!("{}m", elapsed / 60),
        3_600..=86_399 => format!("{}h", elapsed / 3_600),
        86_400..=1_209_599 => format!("{}d", elapsed / 86_400),
        1_209_600..=5_183_999 => format!("{}w", elapsed / 604_800),
        5_184_000..=31_535_999 => format!("{}mo", elapsed / 2_592_000),
        _ => format!("{}y", elapsed / 31_536_000),
    }
}

/// One line of text that ends in an ellipsis when it does not fit. The
/// wrapper takes the width it is given; gpui only truncates text that wraps.
pub(crate) fn ellipsis_line(text: impl Into<SharedString>) -> Div {
    div().min_w_0().overflow_hidden().child(
        div()
            .w_full()
            .text_ellipsis()
            .line_clamp(1)
            .child(text.into()),
    )
}

/// The overview's git line, from the last scan.
pub(crate) fn git_state_line(theme: Theme, state: &GitState) -> AnyElement {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let color = if state.error.is_some() || state.conflicted > 0 || state.operation.is_some() {
        theme.error
    } else if state.changed > 0 || state.ahead > 0 {
        theme.warning
    } else {
        theme.text_disabled
    };
    div()
        .h(px(18.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .font_family(MONO_FONT)
        .text_size(px(9.0))
        .text_color(color)
        .child(
            div()
                .w_full()
                .text_ellipsis()
                .line_clamp(1)
                .child(format!("{} (at last scan)", state.describe(now))),
        )
        .into_any_element()
}

pub(crate) fn file_icon(name: &str) -> IconName {
    if let Some(dot) = name.rfind('.') {
        match &name[dot + 1..] {
            "md" | "txt" | "rst" => IconName::BookOpen,
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "webp" => IconName::GalleryVerticalEnd,
            "sh" | "bash" | "ps1" | "bat" | "cmd" => IconName::SquareTerminal,
            "toml" | "json" | "yaml" | "yml" | "ini" | "conf" => IconName::Settings2,
            _ => IconName::File,
        }
    } else {
        IconName::File
    }
}
