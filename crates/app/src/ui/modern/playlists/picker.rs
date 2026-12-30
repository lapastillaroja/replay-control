use super::*;

#[component]
pub fn PlaylistButton(system: StoredValue<String>, filename: StoredValue<String>) -> impl IntoView {
    let state = playlists();
    let open = move |_| {
        state.picker.set(Some(GameKey {
            system: system.get_value(),
            filename: filename.get_value(),
        }))
    };
    state.modern.then(||view!{
        <button type="button" class="pl-add" on:click=open title=label(Key::PlAdd) aria-label=label(Key::PlAdd)>
            <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                <path d="M3 5h16M3 11h10M3 17h6M17 13v8m-4-4h8"/>
            </svg>
        </button>
    })
}

#[component]
pub fn Picker() -> impl IntoView {
    let state = playlists();
    view! {
        <Show when=move||state.picker.read().is_some()>
            <PickerContent state/>
        </Show>
    }
}

#[component]
fn PickerContent(state: Playlists) -> impl IntoView {
    let game = StoredValue::new(state.picker.get_untracked().expect("open picker"));
    let name = RwSignal::new(String::new());
    let close = move || state.picker.set(None);
    let editor = Editor::new(move |_| name.set(String::new()));
    let lists = LocalResource::new(move || {
        state.revision.track();
        get_playlists(Some(game.get_value()), false)
    });
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        editor.run(
            "",
            Edit::Create {
                name: name.get_untracked(),
                search: None,
                game: Some(game.get_value()),
            },
        );
    };
    let choices = move || {
        lists.get().map(|items|items.map(|cards|cards.into_iter().map(|card|{
        let toggle=move |_|editor.run(&card.playlist.id,if card.member{Edit::Remove(game.get_value())}else{Edit::Add(game.get_value())});
        view!{<button class="form-btn form-btn-secondary pl-choice" aria-pressed=card.member.to_string() on:click=toggle disabled=move||editor.save.pending().get()>
            <span>{card.playlist.name}</span><span>{if card.member{"✓"}else{"+"}}</span>
        </button>}
    }).collect_view()))
    };
    view! {
        <div class="pl-backdrop" on:keydown=move|e|if e.key()=="Escape"{close()}>
            <section class="pl-panel pl-picker" role="dialog" aria-modal="true" aria-label=label(Key::PlAdd)>
                <h2 class="section-title">{label(Key::PlAdd)}</h2>
                <p class="form-hint">{game.get_value().filename}</p>
                <ErrorBoundary fallback=move |_|view!{<p role="alert">{label(Key::PlError)}</p>}>
                    <Transition fallback=move||view!{<p>{label(Key::CommonLoading)}</p>}>{choices}</Transition>
                </ErrorBoundary>
                <form class="pl-tools" on:submit=create>
                    <input class="form-input" autofocus maxlength="80" bind:value=name placeholder=label(Key::PlName) aria-label=label(Key::PlName)/>
                    <button class="form-btn pl-primary" disabled=move||name.read().trim().is_empty()||editor.save.pending().get()>{label(Key::PlCreate)}</button>
                </form>
                {editor.message()}
                <button class="form-btn pl-done" on:click=move |_|close()>{label(Key::PlDone)}</button>
            </section>
        </div>
    }
}
