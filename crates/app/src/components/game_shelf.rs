use crate::i18n::{Key, t, use_i18n};
use leptos::{ev, html::Div, prelude::*};

#[component]
pub fn GameShelf(#[prop(optional)] row: NodeRef<Div>, children: Children) -> impl IntoView {
    let i18n = use_i18n();
    let edges = RwSignal::new((false, false));
    let measure = move || {
        if let Some(el) = row.get_untracked() {
            let left = el.scroll_left();
            let next = (left > 1, left + el.client_width() + 1 < el.scroll_width());
            if edges.get_untracked() != next {
                edges.set(next);
            }
        }
    };
    Effect::new(move |_| {
        row.track();
        measure();
        let listener = window_event_listener(ev::resize, move |_| measure());
        on_cleanup(move || listener.remove());
    });
    let scroll = move |direction| {
        if let Some(el) = row.get_untracked() {
            el.set_scroll_left(el.scroll_left() + direction * el.client_width() * 4 / 5);
        }
    };
    view! {
        <div class="game-shelf">
            <div class="scroll-card-row" node_ref=row on:scroll=move |_| measure()>{children()}</div>
            <button class="shelf-prev" disabled=move || !edges.get().0
                aria-label=move || t(i18n.locale.get(), Key::ShelfPrevious)
                on:click=move |_| scroll(-1)>"‹"</button>
            <button class="shelf-next" disabled=move || !edges.get().1
                aria-label=move || t(i18n.locale.get(), Key::ShelfNext)
                on:click=move |_| scroll(1)>"›"</button>
        </div>
    }
}
