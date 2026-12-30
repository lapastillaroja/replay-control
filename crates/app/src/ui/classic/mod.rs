pub mod settings;
use crate::components::nav::MainNav;
use leptos::prelude::*;
use leptos_router::components::A;

#[component]
pub fn Layout(children: Children) -> impl IntoView {
    view! {
            <div class="app">
                <header
                    class="top-bar"
                >
                    <h1 class="app-title">
                        <A href="/" attr:class="app-title-link">
                            <img
                                class="top-bar-icon"
                                src="/static/branding/rc-arcade-knight-transparent.png"
                                alt=""
                                aria-hidden="true"
                            />
                            <span class="app-logo" aria-label="Replay Control"></span>
                        </A>
                    </h1>
                </header>

                {children()}
                <MainNav />
            </div>
    }
}
