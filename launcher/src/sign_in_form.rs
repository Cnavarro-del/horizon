//! The Ely.By sign-in form: the username and password fields, and the button that sends them
//! to the auth server. The password is masked and never written anywhere but the keychain.

use super::*;
use crate::{pad_nav, glass_ui::{self as ui, white, Tone}};
use horizon_launcher::ely_by;
use gpui::KeyDownEvent;

impl Launcher {
    /// The two-factor code field, shown when Ely.By says the account needs one.
    pub(crate) fn sign_in_two_factor_field(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let focused = self.sign_in_two_factor_focused;
        let field = div()
            .id("sign-in-two-factor")
            .track_focus(&self.sign_in_two_factor_focus)
            .child(pad_nav::field(&self.sign_in_two_factor_focus))
            .flex()
            .items_center()
            .w_full()
            .h(px(34.))
            .px(px(12.))
            .overflow_hidden()
            .border_2()
            .border_color(if focused { t.accent } else { t.outline })
            .bg(t.well)
            .font_family(theme::MONO)
            .text_size(px(13.))
            .cursor_text()
            .child(line_edit::content(
                &self.sign_in_two_factor,
                &t,
                focused,
                false,
                false,
                "6-digit code",
            ))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.sign_in_two_factor_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.sign_in_two_factor, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => this.submit_two_factor(),
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(field, cx, |this| &mut this.sign_in_two_factor)
    }

    /// The username field.
    pub(crate) fn sign_in_username_field(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let focused = self.sign_in_username_focused;
        let field = div()
            .id("sign-in-username")
            .track_focus(&self.sign_in_username_focus)
            .child(pad_nav::field(&self.sign_in_username_focus))
            .flex()
            .items_center()
            .w_full()
            .h(px(34.))
            .px(px(12.))
            .overflow_hidden()
            .border_2()
            .border_color(if focused { t.accent } else { t.outline })
            .bg(t.well)
            .font_family(theme::MONO)
            .text_size(px(13.))
            .cursor_text()
            .child(line_edit::content(
                &self.sign_in_username,
                &t,
                focused,
                false,
                false,
                "Username or email",
            ))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.sign_in_username_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.sign_in_username, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => {
                        window.focus(&this.sign_in_password_focus, cx);
                    }
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(field, cx, |this| &mut this.sign_in_username)
    }

    /// The password field (masked).
    pub(crate) fn sign_in_password_field(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        let focused = self.sign_in_password_focused;
        let field = div()
            .id("sign-in-password")
            .track_focus(&self.sign_in_password_focus)
            .child(pad_nav::field(&self.sign_in_password_focus))
            .flex()
            .items_center()
            .w_full()
            .h(px(34.))
            .px(px(12.))
            .overflow_hidden()
            .border_2()
            .border_color(if focused { t.accent } else { t.outline })
            .bg(t.well)
            .font_family(theme::MONO)
            .text_size(px(13.))
            .cursor_text()
            .child(line_edit::content(
                &self.sign_in_password,
                &t,
                focused,
                false,
                true,
                "Password",
            ))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.sign_in_password_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match line_edit::handle(&mut this.sign_in_password, ev, cx) {
                    line_edit::Key::Pass => return,
                    line_edit::Key::Escape => window.blur(cx),
                    line_edit::Key::Enter => this.submit_sign_in(),
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
            }));
        line_edit::mouse(field, cx, |this| &mut this.sign_in_password)
    }

    /// The whole form: username, password and the sign-in button.
    pub(crate) fn sign_in_form(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let busy = matches!(
            self.sign_in_state,
            Some(SignInState::Starting | SignInState::Authenticating | SignInState::Working(_))
        );
        // The account asked for a two-factor code: only that field is shown now.
        if matches!(self.sign_in_state, Some(SignInState::TwoFactorNeeded)) {
            let ready = !self.sign_in_two_factor.text().trim().is_empty();
            let send = button("sign-in-two-factor-submit", "Send code", Kind::Primary, &t);
            let send = if ready {
                send.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.submit_two_factor();
                    cx.notify();
                }))
            } else {
                disabled(send)
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .child(
                    div()
                        .text_color(t.danger)
                        .child(tr(
                            "This Ely.By account is protected with two-factor authentication. \
                             Type the code from your authenticator app.",
                        )),
                )
                .child(self.sign_in_two_factor_field(cx))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .mt(px(2.))
                        .child(send.into_any_element()),
                );
        }
        let oauth_configured = ely_by::oauth2::OAuthConfig::is_configured();
        let oauth_button = button("sign-in-oauth", "Sign in with Ely.By (browser)", Kind::Primary, &t);
        let oauth_button = if !busy && oauth_configured {
            oauth_button.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.start_oauth_sign_in();
                cx.notify();
            }))
        } else {
            disabled(oauth_button)
        };

        let ready = !self.sign_in_username.text().is_empty()
            && !self.sign_in_password.text().is_empty();
        let sign_in = button("sign-in-submit", "Sign in with username/password", Kind::Secondary, &t);
        let sign_in = if ready && !busy {
            sign_in.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.submit_sign_in();
                cx.notify();
            }))
        } else {
            disabled(sign_in)
        };

        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full();

        // Primary: OAuth2 browser flow
        if oauth_configured {
            form = form.child(
                div()
                    .flex()
                    .justify_center()
                    .child(oauth_button.into_any_element()),
            );
            form = form.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().h(px(1.)).bg(t.outline))
                    .child(ui::text(12., FontWeight::NORMAL, 0.5).child(tr("or")))
                    .child(div().flex_1().h(px(1.)).bg(t.outline)),
            );
        }

        // Fallback: username/password form
        form = form
            .child(self.sign_in_username_field(cx))
            .child(self.sign_in_password_field(cx))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .mt(px(2.))
                    .child(sign_in.into_any_element()),
            );

        form
    }
}
