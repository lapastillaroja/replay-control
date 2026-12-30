use super::*;

use leptos_router::components::Redirect;

#[component]
pub fn PlaylistManager() -> impl IntoView {
    let state = playlists();
    let name = RwSignal::new(String::new());
    let editor = Editor::new(move |_| name.set(String::new()));
    let data = Resource::new(move || state.revision.get(), |_| get_playlists(None, false));
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        editor.run(
            "",
            Edit::Create {
                name: name.get_untracked(),
                search: None,
                game: None,
            },
        );
    };
    let rows = move || {
        data.get().map(|result| {
            result.map(|lists|{
        let count=lists.len();
        view!{
            {(count==0).then(||view!{<p class="form-hint">{label(Key::SearchEmptySaved)}</p>})}
            {lists.into_iter().enumerate().map(|(i,card)|view!{
                <ManagerRow card position=i+1 count editor/>
            }).collect_view()}
        }
    })
        })
    };
    view! {
        {(!state.modern).then(||view!{<Redirect path="/settings"/>})}
        <div class="page pl-page">
            <div class="pl-tools pl-manager-title">
                <h1 class="page-title">{label(Key::MyPlaylists)}</h1>
                <button class="form-btn form-btn-secondary" on:click=move |_|editor.run("",Edit::NewestFirst)>{label(Key::PlNewest)}</button>
            </div>
            <div class="pl-panel">
                <form class="pl-tools pl-create" on:submit=create>
                    <input class="form-input" maxlength="80" bind:value=name placeholder=label(Key::PlName) aria-label=label(Key::PlName)/>
                    <button class="form-btn pl-primary" disabled=move||name.read().trim().is_empty()||editor.save.pending().get()>{label(Key::PlCreate)}</button>
                    <A href="/search" attr:class="form-btn form-btn-secondary pl-link">"+ "{label(Key::PlSmart)}</A>
                </form>
                {editor.message()}
            </div>
            <ErrorBoundary fallback=move |_|view!{<p role="alert">{label(Key::PlError)}</p>}>
                <Transition fallback=move||view!{<p>{label(Key::CommonLoading)}</p>}>{rows}</Transition>
            </ErrorBoundary>
        </div>
    }
}

#[component]
fn ManagerRow(card: PlaylistCard, position: usize, count: usize, editor: Editor) -> impl IntoView {
    let locale = use_i18n().locale;
    let id = StoredValue::new(card.playlist.id.clone());
    let category = kind(&card.playlist);
    let amount = card.count.to_string();
    let href = path(&card.playlist.id);
    let cover = card.covers.into_iter().take(1).collect::<Vec<_>>();
    view! {
        <section class="pl-panel pl-manager">
            <A href=href attr:class="pl-title">
                <Art covers=cover/>
                <span><strong>{card.playlist.name}</strong><small>{label(category)}" · "{move||tf(locale.get(),Key::PlCount,&[&amount])}</small></span>
            </A>
            <div class="pl-tools">
                <button class="form-btn form-btn-secondary" disabled=position==1 aria-label=label(Key::PlUp) on:click=move |_|editor.run(&id.get_value(),Edit::Move(position-1))><ActionSvg icon=ActionIcon::Up/></button>
                <button class="form-btn form-btn-secondary" disabled=position==count aria-label=label(Key::PlDown) on:click=move |_|editor.run(&id.get_value(),Edit::Move(position+1))><ActionSvg icon=ActionIcon::Down/></button>
                <EditLink id=card.playlist.id/>
            </div>
        </section>
    }
}

#[component]
pub(super) fn EditLink(id: String) -> impl IntoView {
    view! {<A attr:title=label(Key::PlEdit) attr:aria-label=label(Key::PlEdit) href=format!("{}?edit=true",path(&id)) attr:class="form-btn form-btn-secondary pl-link">{action(ActionIcon::Edit,Key::PlEdit)}</A>}
}
