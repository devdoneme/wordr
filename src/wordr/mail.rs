use laravel::mail::{self, Message};

/// Sends a plain-text email. Failures are logged: a mail server that is down
/// must not break the page that triggered the message.
pub async fn send(to: &str, subject: &str, body: &str) {
    let subject = subject.replace(['\r', '\n'], " ");

    if let Err(error) = mail::to(to)
        .send(Message::new().subject(subject).text(body.to_owned()))
        .await
    {
        tracing::warn!("email to a user failed: {error}");
    }
}
