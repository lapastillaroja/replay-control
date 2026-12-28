use crate::i18n::{Key, t, use_i18n};
use leptos::{html::Div, prelude::*};
#[cfg(feature = "hydrate")]
use send_wrapper::SendWrapper;
#[cfg(feature = "hydrate")]
use wasm_bindgen::{JsCast, prelude::Closure};
#[cfg(feature = "hydrate")]
use web_sys::ResizeObserver;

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
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        let Some(element) = row.get() else { return };
        // Suspense can mount a shelf before it participates in layout.
        let callback = Closure::<dyn FnMut()>::new(measure);
        let Ok(observer) = ResizeObserver::new(callback.as_ref().unchecked_ref()) else {
            measure();
            return;
        };
        observer.observe(&element);
        if let Some(card) = element.first_element_child() {
            observer.observe(&card);
        }
        let cleanup = SendWrapper::new((observer, callback));
        on_cleanup(move || {
            let (observer, _callback) = cleanup.take();
            observer.disconnect();
        });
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
