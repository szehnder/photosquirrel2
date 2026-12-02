//! Reports in the app (spec `telemetry`, `settings` "Privacy group"; ADR-0130, ADR-0138): the one-time health
//! question, the crash-report card, the Settings > General > Privacy group and "See exactly what is sent".
//!
//! [`TelemetryService`] does the work off the UI thread. [`TelemetryModel`] keeps its latest [`Snapshot`] (read on
//! a background executor) and runs its ticks on the app's executor clock, so headless tests can idle for days of
//! app time. Nothing here opens a connection: the service decides, and it records and sends nothing while reports
//! are undecided or off, or while this build has no collector address.

use std::time::Instant;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ps_model::settings::{CrashReports, HealthReports};
use ps_service::telemetry::{Availability, Snapshot, TelemetryService};
use ps_service::updates::{TICK, now_secs};
use ui_theme::Tokens;

use crate::assets::IconName;
use crate::settings::AppSettings;
use crate::shell::Shell;
use crate::updates_ui::UpdateHub;
use crate::views::kit::{self, Tone};

/// The text of the health-report question, word for word.
pub const QUESTION_TITLE: &str = "Help make updates reliable";
pub const QUESTION_BODY: &str = "PhotoSquirrel can send a small anonymous report, at most once a day: its version, \
     your operating system and whether updates worked. Nothing about you, your files or your photos, and no ID \
     that could link one report to the next. Your IP address is not stored; like any internet request it is visible \
     to the network and to the collector's host while it travels.";
/// The plain statement about the sender's address, shared by the card, the dialog and `docs/telemetry.md`.
pub const IP_NOTE: &str = "Your IP address is not stored. Like any internet request, it is visible to the network \
     and to the collector's host while it travels.";
pub const SEE_SENT: &str = "See exactly what is sent";
pub const CRASH_TITLE: &str = "PhotoSquirrel stopped unexpectedly last time";
pub const CRASH_BODY: &str = "This is the whole crash report. It holds the version, your operating system and the \
     place in PhotoSquirrel's code where it stopped. It never holds a message, a file name or a path. Nothing is \
     sent unless you choose Send.";

/// The app's telemetry model, when this build has one (`main` installs it; tests may).
#[derive(Clone)]
pub struct TelemetryHub(pub Entity<TelemetryModel>);

impl Global for TelemetryHub {}

impl TelemetryHub {
    pub fn model(cx: &App) -> Option<Entity<TelemetryModel>> {
        cx.try_global::<TelemetryHub>().map(|h| h.0.clone())
    }
}

pub struct TelemetryModel {
    service: TelemetryService,
    snapshot: Option<Snapshot>,
    started: (i64, Instant),
    /// The update question was still open when this session started: the health question waits for the next one.
    update_question_open_at_start: bool,
    card_closed: bool,
    crash_card_closed: bool,
}

/// Install the telemetry model: follows the saved choices, ticks every [`TICK`] of app time.
pub fn install(service: TelemetryService, cx: &mut App) {
    let settings = AppSettings::get(cx);
    let (health, crash, consent) = (
        settings.telemetry.health_reports,
        settings.telemetry.crash_reports,
        settings.telemetry.consent_endpoint.clone(),
    );
    let update_question_open = settings.updates.mode == ps_model::settings::UpdateMode::Undecided;
    // The choices are applied here, on the executor, so a turn-off that deletes files never waits on the UI.
    let applied = service.clone();
    service.set_choices_atomic_for(health, crash, &consent);
    cx.background_executor()
        .spawn(async move { applied.set_choices_for(health, crash, &consent) })
        .detach();
    let started = (now_secs(), cx.background_executor().now());
    let model = cx.new(|_| TelemetryModel {
        service: service.clone(),
        snapshot: None,
        started,
        update_question_open_at_start: update_question_open,
        card_closed: false,
        crash_card_closed: false,
    });
    let followed = model.clone();
    cx.observe_global::<AppSettings>(move |cx| {
        let s = AppSettings::get(cx);
        let (health, crash) = (s.telemetry.health_reports, s.telemetry.crash_reports);
        let consent = s.telemetry.consent_endpoint.clone();
        followed.update(cx, |m, cx| m.follow(health, crash, consent, cx));
    })
    .detach();
    let weak = model.downgrade();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            let Ok((service, now)) = weak.update(cx, |m, cx| (m.service.clone(), m.now(cx))) else {
                break;
            };
            cx.background_executor()
                .spawn(async move { service.tick(now) })
                .await;
            if weak.update(cx, |m, cx| m.refresh(cx)).is_err() {
                break;
            }
        }
    })
    .detach();
    cx.set_global(TelemetryHub(model.clone()));
    // Dev only (docs/gpui-notes.md): the first snapshot is read before frame one, so a scripted screenshot of the
    // dialog shows its content. It reads a few small files, which is why the app never does it.
    if std::env::var_os("PHOTOSQUIRREL_TELEMETRY_SYNC_SNAPSHOT").is_some() {
        let snapshot = service.snapshot(AppSettings::get(cx).updates.mode, now_secs());
        model.update(cx, |m, _| m.snapshot = Some(snapshot));
    }
    model.update(cx, |m, cx| m.refresh(cx));
}

/// The first frame was drawn: record `active_day` and the install outcomes of this start, off the UI thread.
pub fn first_frame(cx: &mut App) {
    let Some(model) = TelemetryHub::model(cx) else {
        return;
    };
    let mode = AppSettings::get(cx).updates.mode;
    let (service, now) = model.update(cx, |m, cx| (m.service.clone(), m.now(cx)));
    cx.spawn(async move |cx| {
        cx.background_executor()
            .spawn(async move { service.first_frame(mode, now) })
            .await;
        model.update(cx, |m, cx| m.refresh(cx));
    })
    .detach();
}

impl TelemetryModel {
    pub fn service(&self) -> &TelemetryService {
        &self.service
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// Seconds since the epoch: the wall clock, or the executor's time since start when that is ahead.
    pub fn now(&self, cx: &App) -> i64 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.started.1);
        let app_time = self.started.0 + i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX / 2);
        now_secs().max(app_time)
    }

    /// Re-read what the UI shows, on a background executor.
    pub fn refresh(&mut self, cx: &mut Context<'_, Self>) {
        let service = self.service.clone();
        let mode = AppSettings::get(cx).updates.mode;
        let now = self.now(cx);
        let job = cx
            .background_executor()
            .spawn(async move { service.snapshot(mode, now) });
        cx.spawn(async move |this, cx| {
            let snapshot = job.await;
            let _ = this.update(cx, |m, cx| {
                if m.snapshot.as_ref() != Some(&snapshot) {
                    m.snapshot = Some(snapshot);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The saved choices changed: apply them (deleting what must go, off the UI thread).
    fn follow(
        &mut self,
        health: HealthReports,
        crash: CrashReports,
        consent: String,
        cx: &mut Context<'_, Self>,
    ) {
        let (health, crash) = self.service.effective(health, crash, &consent);
        if self.service.health() == health && self.service.crash() == crash {
            return;
        }
        let opted_in = health == HealthReports::On && self.service.health() != HealthReports::On;
        // The choice itself takes effect at once; the files follow on the executor.
        self.service.set_choices_atomic(health, crash);
        let service = self.service.clone();
        let mode = AppSettings::get(cx).updates.mode;
        let now = self.now(cx);
        let job = cx.background_executor().spawn(async move {
            service.set_choices(health, crash);
            if opted_in {
                // Marks what already happened as seen, and records today's `active_day`.
                service.first_frame(mode, now);
            }
        });
        cx.spawn(async move |this, cx| {
            job.await;
            let _ = this.update(cx, |m, cx| m.refresh(cx));
        })
        .detach();
        cx.notify();
    }

    /// Answer the question: "Share anonymous reports" or "No thanks". Saved at once.
    pub fn answer(&mut self, share: bool, cx: &mut Context<'_, Self>) {
        let choice = if share {
            HealthReports::On
        } else {
            HealthReports::Off
        };
        let address = self.service.consent_address();
        let _ = AppSettings::update(cx, |s| s.telemetry.set_health_for(choice, &address));
        self.card_closed = true;
        cx.notify();
    }

    /// Whether the health question is shown now: never while the update question is open or was open at start,
    /// only when reports can be sent, only once.
    pub fn asks(&self, cx: &App) -> bool {
        let s = AppSettings::get(cx);
        let update_open = UpdateHub::model(cx).is_some_and(|m| m.read(cx).asks_in_banner())
            || s.updates.mode == ps_model::settings::UpdateMode::Undecided;
        // The effective choice: an "on" given for another address (or none) counts as not answered.
        self.service.health() == HealthReports::Undecided
            && self.service.availability() == Availability::Ready
            && !self.update_question_open_at_start
            && !update_open
            && !self.card_closed
    }

    /// The stored crash report to show, when crash reports are on "ask".
    pub fn pending_crash(&self) -> Option<&str> {
        if self.crash_card_closed {
            return None;
        }
        self.snapshot.as_ref()?.pending_crash.as_deref()
    }

    /// The crash card's answers: send once, discard, or always send.
    pub fn answer_crash(&mut self, answer: CrashAnswer, cx: &mut Context<'_, Self>) {
        self.crash_card_closed = true;
        if answer == CrashAnswer::Always {
            let address = self.service.consent_address();
            let _ = AppSettings::update(cx, |s| {
                s.telemetry.set_crash_for(CrashReports::Always, &address);
            });
        }
        let service = self.service.clone();
        let now = self.now(cx);
        let job = cx.background_executor().spawn(async move {
            if let Some(stored) = service.pending_crash(now) {
                match answer {
                    CrashAnswer::Discard => service.discard_crash(&stored),
                    CrashAnswer::Send | CrashAnswer::Always => {
                        service.send_crash(&stored, now);
                    }
                }
            }
        });
        cx.spawn(async move |this, cx| {
            job.await;
            let _ = this.update(cx, |m, cx| m.refresh(cx));
        })
        .detach();
        cx.notify();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashAnswer {
    Send,
    Discard,
    Always,
}

// ---- the cards -------------------------------------------------------------------------------------------

/// The health-report question as a banner above the central view, or the crash card.
pub(crate) fn banner(shell: &Shell, cx: &mut Context<'_, Shell>) -> Option<AnyElement> {
    let model = TelemetryHub::model(cx)?;
    if shell.shows_onboarding() || shell.summary().ready().is_none() {
        return None;
    }
    // The update question and notices come first: one question at a time.
    if UpdateHub::model(cx).is_some_and(|m| {
        let m = m.read(cx);
        m.asks_in_banner() || m.status().notice.is_some()
    }) {
        return None;
    }
    let m = model.read(cx);
    let shell_entity = cx.entity().downgrade();
    if let Some(report) = m.pending_crash().map(str::to_owned) {
        return Some(crash_card(&model, &report, cx));
    }
    if !m.asks(cx) {
        return None;
    }
    let (yes, no, closer) = (model.clone(), model.clone(), model.clone());
    Some(crate::updates_ui::frame(
        "telemetry-question",
        IconName::ShieldCheck,
        false,
        vec![
            crate::updates_ui::texts(
                "telemetry-question-title",
                QUESTION_TITLE.into(),
                Some(QUESTION_BODY.into()),
                cx,
            )
            .child(kit::button(
                "telemetry-question-see",
                SEE_SENT,
                None,
                Tone::Ghost,
                kit::on(move |_, w, cx| {
                    if let Some(shell) = shell_entity.upgrade() {
                        shell.update(cx, |s, cx| s.open_sent_dialog(w, cx));
                    }
                }),
                cx,
            ))
            .into_any_element(),
            h_flex()
                .gap(Tokens::space(2.0))
                // Equal weight, neither preselected or focused: Enter and Space answer nothing.
                .child(kit::button(
                    "telemetry-question-yes",
                    "Share anonymous reports",
                    None,
                    Tone::Secondary,
                    kit::on(move |_, _, cx| yes.update(cx, |m, cx| m.answer(true, cx))),
                    cx,
                ))
                .child(kit::button(
                    "telemetry-question-no",
                    "No thanks",
                    None,
                    Tone::Secondary,
                    kit::on(move |_, _, cx| no.update(cx, |m, cx| m.answer(false, cx))),
                    cx,
                ))
                .into_any_element(),
            // Closing the card is "No thanks".
            crate::updates_ui::close(
                "telemetry-question-close",
                std::rc::Rc::new(move |_, _, cx| closer.update(cx, |m, cx| m.answer(false, cx))),
                cx,
            ),
        ],
        cx,
    ))
}

fn crash_card(model: &Entity<TelemetryModel>, report: &str, cx: &App) -> AnyElement {
    let colors = *ui_theme::colors(cx);
    let (send, discard, always) = (model.clone(), model.clone(), model.clone());
    crate::updates_ui::frame(
        "telemetry-crash",
        IconName::TriangleAlert,
        false,
        vec![
            v_flex()
                .flex_1()
                .min_w(Tokens::size(240.0))
                .gap(Tokens::space(2.0))
                .child(crate::updates_ui::texts(
                    "telemetry-crash-title",
                    CRASH_TITLE.into(),
                    Some(CRASH_BODY.into()),
                    cx,
                ))
                .child(
                    div()
                        .id("telemetry-crash-report")
                        .test_support()
                        .aria_label(SharedString::from(report.to_owned()))
                        .w_full()
                        .p(Tokens::space(2.0))
                        .rounded(Tokens::RADIUS_MD)
                        .bg(colors.inset())
                        .border_1()
                        .border_color(colors.border_strong)
                        .font_family(ui_theme::fonts::MONO_FONT_FAMILY)
                        .text_size(Tokens::text_mono())
                        .text_color(colors.text)
                        .child(report.to_owned()),
                )
                .into_any_element(),
            h_flex()
                .gap(Tokens::space(2.0))
                .flex_wrap()
                .child(kit::button(
                    "telemetry-crash-send",
                    "Send",
                    None,
                    Tone::Secondary,
                    kit::on(move |_, _, cx| {
                        send.update(cx, |m, cx| m.answer_crash(CrashAnswer::Send, cx))
                    }),
                    cx,
                ))
                .child(kit::button(
                    "telemetry-crash-discard",
                    "Don't send",
                    None,
                    Tone::Secondary,
                    kit::on(move |_, _, cx| {
                        discard.update(cx, |m, cx| m.answer_crash(CrashAnswer::Discard, cx))
                    }),
                    cx,
                ))
                .child(kit::button(
                    "telemetry-crash-always",
                    "Always send",
                    None,
                    Tone::Secondary,
                    kit::on(move |_, _, cx| {
                        always.update(cx, |m, cx| m.answer_crash(CrashAnswer::Always, cx))
                    }),
                    cx,
                ))
                .into_any_element(),
        ],
        cx,
    )
}

// ---- Settings > General > Privacy -----------------------------------------------------------------------------

/// The state lines of the Privacy group and its "See exactly what is sent" button, below the two settings rows.
pub(crate) fn privacy_status(cx: &App) -> Option<AnyElement> {
    let model = TelemetryHub::model(cx)?;
    let m = model.read(cx);
    let colors = *ui_theme::colors(cx);
    let now = m.now(cx);
    let health = m.service.health();
    let (unavailable, last, stopped) = match &m.snapshot {
        Some(s) => (
            m.service.unavailable_text(),
            match s.sent.first() {
                Some(r) => format!("Last report: {}", r.day),
                None => "Nothing has been sent".to_owned(),
            },
            s.stopped,
        ),
        None => (
            m.service.unavailable_text(),
            "Nothing has been sent".to_owned(),
            false,
        ),
    };
    let line = |id: &'static str, text: String| {
        div()
            .id(id)
            .test_support()
            .aria_label(SharedString::from(text.clone()))
            .text_size(Tokens::text_sm())
            .text_color(colors.text_muted)
            .child(text)
    };
    let _ = now;
    let opener = |cx: &App| {
        kit::button(
            "settings-privacy-see",
            SEE_SENT,
            None,
            Tone::Secondary,
            Some(
                std::rc::Rc::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                    if let Some(shell) = Shell::for_window(w, cx) {
                        shell.update(cx, |s, cx| s.open_sent_dialog(w, cx));
                    }
                }) as kit::ClickHandler,
            ),
            cx,
        )
    };
    Some(
        v_flex()
            .id("settings-privacy")
            .test_support()
            .w_full()
            .gap(Tokens::space(1.5))
            .py(Tokens::space(3.0))
            .border_b_1()
            .border_color(colors.border)
            .child(line("settings-privacy-last", last))
            .children(unavailable.map(|t| line("settings-privacy-unavailable", t)))
            .when(stopped, |d| {
                d.child(line(
                    "settings-privacy-retired",
                    "Reporting has been switched off by the project".into(),
                ))
            })
            .when(health == HealthReports::Undecided, |d| {
                d.child(line(
                    "settings-privacy-undecided",
                    "You have not chosen yet.".into(),
                ))
            })
            .child(div().child(opener(cx)))
            .into_any_element(),
    )
}

// ---- See exactly what is sent -------------------------------------------------------------------------------

pub enum SentEvent {
    Close,
}

/// "See exactly what is sent": the report waiting, the last reports sent and an example, as exact text.
pub struct SentDialog {
    model: Entity<TelemetryModel>,
    focus: FocusHandle,
}

impl EventEmitter<SentEvent> for SentDialog {}

impl SentDialog {
    pub fn new(model: Entity<TelemetryModel>, cx: &mut Context<'_, Self>) -> Self {
        // The files are read on a background executor; the dialog redraws when they arrive.
        model.update(cx, |m, cx| m.refresh(cx));
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            focus: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }
}

impl Focusable for SentDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn block(id: impl Into<SharedString>, text: String, cx: &App) -> AnyElement {
    let colors = *ui_theme::colors(cx);
    div()
        .id(id.into())
        .test_support()
        .aria_label(SharedString::from(text.clone()))
        .w_full()
        .p(Tokens::space(2.5))
        .rounded(Tokens::RADIUS_MD)
        .bg(colors.inset())
        .border_1()
        .border_color(colors.border_strong)
        .font_family(ui_theme::fonts::MONO_FONT_FAMILY)
        .text_size(Tokens::text_mono())
        .text_color(colors.text)
        .child(text)
        .into_any_element()
}

fn heading(text: &'static str, cx: &App) -> AnyElement {
    let colors = *ui_theme::colors(cx);
    div()
        .pt(Tokens::space(2.0))
        .text_size(Tokens::text_xs())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.text_faint)
        .child(text)
        .into_any_element()
}

impl Render for SentDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = *ui_theme::colors(cx);
        let model = self.model.read(cx);
        let snapshot = model.snapshot().cloned();
        let health = model.service().health();
        let mut body = v_flex()
            .id("telemetry-sent-body")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(Tokens::space(2.0))
            .px(Tokens::space(5.0))
            .py(Tokens::space(4.0))
            .text_size(Tokens::text_sm());
        let mut copy_text = String::new();
        if let Some(s) = &snapshot {
            if let Some(waiting) = &s.waiting {
                body = body.child(heading("WAITING TO BE SENT", cx)).child(block(
                    "telemetry-sent-waiting",
                    waiting.clone(),
                    cx,
                ));
                copy_text = waiting.clone();
            } else if health == HealthReports::On && s.availability == Availability::Ready {
                body = body.child(
                    div()
                        .id("telemetry-sent-nothing-waiting")
                        .test_support()
                        .text_color(colors.text_muted)
                        .child("Nothing is waiting to be sent."),
                );
            }
            if health != HealthReports::On || s.availability != Availability::Ready {
                body = body
                    .child(heading("EXAMPLE - NOTHING HAS BEEN SENT", cx))
                    .child(block("telemetry-sent-example", s.example.clone(), cx));
                copy_text = s.example.clone();
            }
            if !s.sent.is_empty() {
                body = body.child(heading("SENT (THE LAST 10)", cx));
                for (i, r) in s.sent.iter().enumerate() {
                    body = body
                        .child(
                            div()
                                .text_size(Tokens::text_xs())
                                .text_color(colors.text_faint)
                                .child(format!("{} to {}", r.day, r.address)),
                        )
                        .child(block(
                            format!("telemetry-sent-last-{i}"),
                            r.body.clone(),
                            cx,
                        ));
                }
            }
        } else {
            body = body.child(
                div()
                    .id("telemetry-sent-loading")
                    .test_support()
                    .text_color(colors.text_muted)
                    .child("Reading the report..."),
            );
        }
        let where_to = match snapshot.as_ref() {
            None => String::new(),
            Some(s) => match s.address.clone() {
                Some(a) => format!(
                    "Reports go to {a}. Health reports are kept as daily counts; a crash report as a count per \
                     crash with one copy of its stack (no day, no raw report). {IP_NOTE}"
                ),
                None => {
                    "This version has no collector address yet, so nothing can be sent.".to_owned()
                }
            },
        };
        body = body.child(
            div()
                .id("telemetry-sent-where")
                .test_support()
                .aria_label(SharedString::from(where_to.clone()))
                .pt(Tokens::space(2.0))
                .text_color(colors.text_muted)
                .child(where_to),
        );
        let link = "https://github.com/szehnder/photosquirrel2/blob/main/docs/telemetry.md";
        v_flex()
            .id("telemetry-sent")
            .test_support()
            .key_context("TelemetrySent")
            .track_focus(&self.focus)
            .w(Tokens::size(640.0))
            .max_w(window.viewport_size().width * 0.9)
            .max_h(window.viewport_size().height * 0.8)
            .bg(colors.overlay)
            .border_1()
            .border_color(colors.border)
            .rounded(Tokens::RADIUS_LG)
            .shadow_lg()
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .flex_none()
                    .px(Tokens::space(5.0))
                    .pt(Tokens::space(4.0))
                    .pb(Tokens::space(3.0))
                    .items_center()
                    .gap(Tokens::space(3.0))
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .id("telemetry-sent-title")
                            .test_support()
                            .aria_label(SEE_SENT)
                            .flex_1()
                            .min_w_0()
                            .text_size(Tokens::text_lg())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(SEE_SENT),
                    )
                    .child(kit::button(
                        "telemetry-sent-close",
                        "Close",
                        None,
                        Tone::Ghost,
                        kit::on(cx.listener(|_, _, _, cx| cx.emit(SentEvent::Close))),
                        cx,
                    )),
            )
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .flex_none()
                    .flex_wrap()
                    .px(Tokens::space(5.0))
                    .py(Tokens::space(3.0))
                    .gap(Tokens::space(3.0))
                    .items_center()
                    .justify_end()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(kit::button(
                        "telemetry-sent-schema",
                        "Read the schema",
                        Some(IconName::ExternalLink),
                        Tone::Ghost,
                        kit::on(move |_, _, cx| cx.open_url(link)),
                        cx,
                    ))
                    .child(kit::button(
                        "telemetry-sent-copy",
                        "Copy",
                        Some(IconName::Copy),
                        Tone::Secondary,
                        (!copy_text.is_empty()).then(|| {
                            std::rc::Rc::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                            }) as kit::ClickHandler
                        }),
                        cx,
                    )),
            )
    }
}
