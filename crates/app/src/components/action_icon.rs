use leptos::prelude::*;

#[derive(Clone, Copy)]
pub enum ActionIcon {
    Confirm,
    Cancel,
    Save,
    Edit,
    Delete,
    Duplicate,
    Search,
    Upload,
    Covers,
    Systems,
    Stack,
    Featured,
    Panorama,
    Up,
    Down,
    Top,
    Bottom,
}

#[component]
pub fn ActionSvg(icon: ActionIcon) -> impl IntoView {
    let path = match icon {
        ActionIcon::Confirm => "M4 12l5 5L20 6",
        ActionIcon::Cancel => "M6 6l12 12M6 18L18 6",
        ActionIcon::Save => {
            "M15.2 3a2 2 0 0 1 1.4.6l3.8 3.8a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M7 3v5h8 M12 12v7 m-3.5-3.5 3.5-3.5 3.5 3.5"
        }
        ActionIcon::Edit => "m15 5 4 4 M3 21l5-1L21 7a2.8 2.8 0 0 0-4-4L4 16z",
        ActionIcon::Delete => "M3 6h18 M9 6V3h6v3 M5 6l1 15h12l1-15 M10 10v7 M14 10v7",
        ActionIcon::Duplicate => "M9 9h12v12H9z M15 5V3H3v12h2",
        ActionIcon::Search => "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0 M15 15l6 6",
        ActionIcon::Upload => "M12 15V3 M7 8l5-5 5 5 M4 15v5h16v-5",
        ActionIcon::Covers => "M5 3h14v18H5z M5 17l5-6 3 3 2-2 4 5 M14 7h1",
        ActionIcon::Systems => {
            "M6 6h12q2 0 3 5l1 6q0 4-3 2l-4-4H9l-4 4q-3 2-3-2l1-6q1-5 3-5z M6 11h4 M8 9v4 M15 12h.1 M18 10h.1"
        }
        ActionIcon::Stack => "M3 9h12v12H3z M6 6h12v12 M9 3h12v12",
        ActionIcon::Featured => "M7 4h10v16H7z M4 7H2v10h2 M20 7h2v10h-2",
        ActionIcon::Panorama => "M2 5h20v14H2z M9 5v14 M15 5v14",
        ActionIcon::Up => "M12 20V4 M5 11l7-7 7 7",
        ActionIcon::Down => "M12 4v16 M5 13l7 7 7-7",
        ActionIcon::Top => "M4 3h16 M12 21V7 M6 13l6-6 6 6",
        ActionIcon::Bottom => "M4 21h16 M12 3v14 M6 11l6 6 6-6",
    };
    view! {
        <svg class="action-icon" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d=path/>
        </svg>
    }
}
