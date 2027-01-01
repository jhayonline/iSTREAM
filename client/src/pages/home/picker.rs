//! The small dialog that asks which season and episode to play, or whether
//! a title is a film or a series. It stands in for the browser's own
//! prompt box, which cannot be styled.

use futures_channel::oneshot;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// One thing to ask for.
#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    /// A whole number from 1 up, with buttons to step it.
    Number(&'static str),
    /// One of a few named options, as `(value, label)`.
    Choice(&'static str, &'static [(&'static str, &'static str)]),
}

type Reply = Rc<RefCell<Option<oneshot::Sender<Option<Vec<String>>>>>>;

#[derive(Clone)]
struct Pending {
    heading: &'static str,
    about: String,
    fields: Vec<Field>,
    reply: Reply,
}

type Slot = RwSignal<Option<Pending>, LocalStorage>;

thread_local! {
    static SLOT: Cell<Option<Slot>> = const { Cell::new(None) };
}

/// Show the dialog and wait for an answer: one value per field, or `None`
/// when the viewer backs out.
pub async fn ask(heading: &'static str, about: &str, fields: &[Field]) -> Option<Vec<String>> {
    let slot = SLOT.with(Cell::get)?;
    let (send, receive) = oneshot::channel();
    slot.set(Some(Pending {
        heading,
        about: about.to_string(),
        fields: fields.to_vec(),
        reply: Rc::new(RefCell::new(Some(send))),
    }));
    receive.await.ok().flatten()
}

fn first_value(field: Field) -> String {
    match field {
        Field::Number(_) => "1".to_string(),
        Field::Choice(_, options) => options.first().map(|(value, _)| (*value).to_string()).unwrap_or_default(),
    }
}

fn number(text: &str) -> u32 {
    text.trim().parse::<u32>().unwrap_or(1).clamp(1, 9999)
}

#[component]
pub fn PickerDialog() -> impl IntoView {
    let slot: Slot = RwSignal::new_local(None);
    SLOT.with(|cell| cell.set(Some(slot)));
    on_cleanup(|| SLOT.with(|cell| cell.set(None)));

    let values = RwSignal::new(Vec::<String>::new());

    // A new question starts from its defaults, with the first box ready to type in.
    Effect::new(move |_| {
        if let Some(pending) = slot.get() {
            values.set(pending.fields.iter().copied().map(first_value).collect());
        }
    });
    Effect::new(move |_| {
        if slot.with(Option::is_some) {
            request_animation_frame(|| {
                let first = document()
                    .get_element_by_id("picker-field-0")
                    .and_then(|found| found.dyn_into::<web_sys::HtmlInputElement>().ok());
                if let Some(input) = first {
                    let _ = input.focus();
                    input.select();
                } else if let Some(panel) = document()
                    .get_element_by_id("picker-panel")
                    .and_then(|found| found.dyn_into::<web_sys::HtmlElement>().ok())
                {
                    // Nothing to type into: focus the dialog so Enter and Escape still work.
                    let _ = panel.focus();
                }
            });
        }
    });

    let finish = move |answer: Option<Vec<String>>| {
        if let Some(pending) = slot.get_untracked() {
            if let Some(send) = pending.reply.borrow_mut().take() {
                let _ = send.send(answer);
            }
        }
        slot.set(None);
    };
    let submit = move || {
        let fields = slot.with_untracked(|pending| pending.as_ref().map(|p| p.fields.clone()).unwrap_or_default());
        let answer = values
            .get_untracked()
            .into_iter()
            .zip(fields)
            .map(|(value, field)| match field {
                Field::Number(_) => number(&value).to_string(),
                Field::Choice(..) => value,
            })
            .collect();
        finish(Some(answer));
    };
    let set = move |index: usize, value: String| {
        values.update(|all| {
            if let Some(slot) = all.get_mut(index) {
                *slot = value;
            }
        });
    };
    let value_at = move |index: usize| values.with(|all| all.get(index).cloned().unwrap_or_default());

    move || {
        slot.get().map(|pending| {
            let fields = pending
                .fields
                .iter()
                .copied()
                .enumerate()
                .map(|(index, field)| match field {
                    Field::Number(label) => {
                        let id = format!("picker-field-{index}");
                        let step = move |by: i64| {
                            let next = (i64::from(number(&value_at(index))) + by).clamp(1, 9999);
                            set(index, next.to_string());
                        };
                        let input = view! {
                            <input
                                id=id.clone()
                                class="h-12 w-full min-w-0 border-0 bg-transparent text-center font-display text-2xl font-bold text-fg outline-none"
                                type="text"
                                inputmode="numeric"
                                autocomplete="off"
                                maxlength="4"
                                prop:value=move || value_at(index)
                                on:input=move |ev| {
                                    let digits: String = event_target_value(&ev).chars().filter(char::is_ascii_digit).collect();
                                    set(index, digits);
                                }
                            />
                        };
                        view! {
                            <div class="flex min-w-0 flex-1 flex-col gap-2">
                                <label for=id class="text-sm font-semibold text-dim">{label}</label>
                                <div class="flex items-center rounded-2xl border border-line bg-raised p-1 transition focus-within:border-accent focus-within:shadow-[0_0_0_3px_rgba(255,92,122,0.2)]">
                                    <button
                                        type="button"
                                        class="icon-btn border-transparent bg-transparent"
                                        aria-label=format!("Previous {}", label.to_lowercase())
                                        disabled=move || number(&value_at(index)) <= 1
                                        on:click=move |_| step(-1)
                                    >
                                        <svg viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true">
                                            <path d="M6 12h12" />
                                        </svg>
                                    </button>
                                    {input}
                                    <button
                                        type="button"
                                        class="icon-btn border-transparent bg-transparent"
                                        aria-label=format!("Next {}", label.to_lowercase())
                                        on:click=move |_| step(1)
                                    >
                                        <svg viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true">
                                            <path d="M12 6v12M6 12h12" />
                                        </svg>
                                    </button>
                                </div>
                            </div>
                        }
                        .into_any()
                    }
                    Field::Choice(label, options) => view! {
                        <div class="flex min-w-0 flex-1 flex-col gap-2">
                            <span class="text-sm font-semibold text-dim">{label}</span>
                            <div class="flex gap-1 rounded-2xl border border-line bg-raised p-1" role="radiogroup" aria-label=label>
                                {options
                                    .iter()
                                    .map(|(value, name)| {
                                        let chosen = move || value_at(index) == *value;
                                        view! {
                                            <button
                                                type="button"
                                                role="radio"
                                                aria-checked=move || chosen().to_string()
                                                class="h-12 flex-1 rounded-xl text-sm font-semibold transition"
                                                class=("bg-accent", chosen)
                                                class=("text-ink", chosen)
                                                class=("text-dim", move || !chosen())
                                                on:click=move |_| set(index, (*value).to_string())
                                            >
                                                {*name}
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        </div>
                    }
                    .into_any(),
                })
                .collect_view();

            view! {
                <div
                    class="fixed inset-0 z-[60] flex items-end justify-center bg-ink/80 p-3 backdrop-blur-sm sm:items-center"
                    on:click=move |_| finish(None)
                    on:keydown=move |ev| match ev.key().as_str() {
                        "Enter" => {
                            ev.prevent_default();
                            submit();
                        }
                        "Escape" => {
                            ev.stop_propagation();
                            finish(None);
                        }
                        _ => {}
                    }
                >
                    <div
                        id="picker-panel"
                        tabindex="-1"
                        class="w-full max-w-sm rounded-2xl border border-line bg-panel p-5 shadow-2xl shadow-black/60 outline-none"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="picker-title"
                        on:click=|ev| ev.stop_propagation()
                    >
                        <h2 id="picker-title" class="font-display text-xl font-bold tracking-tight text-fg">
                            {pending.heading}
                        </h2>
                        <p class="mt-1 truncate text-sm text-dim">{pending.about.clone()}</p>
                        <div class="mt-5 flex gap-3">{fields}</div>
                        <div class="mt-6 flex justify-end gap-2">
                            <button type="button" class="btn" on:click=move |_| finish(None)>"Cancel"</button>
                            <button type="button" class="btn btn-primary" on:click=move |_| submit()>"Find streams"</button>
                        </div>
                    </div>
                </div>
            }
        })
    }
}
