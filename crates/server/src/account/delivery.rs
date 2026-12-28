//! Fixed destinations. Never put a token, message body or upstream response in a receipt or error.
use super::{EmailService, codes::Purpose};
use chausar_kernel::{Ctx, Dispatch, Error, Result, Secret};
use chausar_net::{Url, secret};
use serde_json::{Value, json};
use std::time::Duration;

#[cfg(test)]
pub(super) struct Fixture(pub String);

fn post(_c: &Ctx, endpoint: &str) -> Result<reqwest::RequestBuilder> {
    #[cfg(test)]
    let endpoint = {
        let fixture = _c.k.ext::<Fixture>().expect("only a loopback fixture in tests");
        assert!(fixture.0.starts_with("http://127.0.0.1:"));
        format!("{}/{}", fixture.0, endpoint.rsplit('/').next().unwrap())
    };
    #[cfg(test)]
    let endpoint = endpoint.as_str();
    secret::may_carry_text(endpoint)?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| Error::unavailable("Email sign-in is unavailable. Try again later."))?;
    Ok(client.post(endpoint))
}

pub(super) fn check_failed() -> Error {
    Error::invalid("Complete a fresh person check and paste the result here.")
}

pub(super) async fn check(
    c: &Ctx,
    service: &EmailService,
    id: &str,
    proof: &Secret,
    purpose: Purpose<'_>,
) -> Result<()> {
    let url = Url::parse(&service.check_url).map_err(|_| check_failed())?;
    let request = post(c, "https://challenges.cloudflare.com/turnstile/v0/siteverify")?
        .json(&json!({"secret":service.turnstile_secret, "response":proof.expose()}));
    c.external(
        purpose.operation(),
        &format!("check:{id}"),
        "Check the Turnstile response",
        json!({}),
        || async {
            if let Ok(reply) = request.send().await
                && reply.status().is_success()
                && let Ok(v) = reply.json::<Value>().await
                && v["success"] == true
                && v["action"] == "chausar_sign_in"
                && v["hostname"].as_str().is_some_and(|h| Some(h) == url.domain())
            {
                return Dispatch::Confirmed(json!({"checked":true}));
            }
            Dispatch::Rejected(check_failed())
        },
    )
    .await?;
    Ok(())
}

pub(super) async fn send(
    c: &Ctx,
    service: &EmailService,
    id: &str,
    email: &str,
    code: &Secret,
    purpose: Purpose<'_>,
    before_send: impl FnOnce() -> Result<()> + Send,
) -> Result<()> {
    let (subject, instructions) = match purpose {
        Purpose::Login(_) => (
            "Chausar sign-in code / चौसर साइन इन कोड",
            "Use this code within 10 minutes to sign in to Chausar. Never share it. If you did not request it, ignore this email.\n\nचौसर में साइन इन करने के लिए 10 मिनट के अंदर इस कोड का इस्तेमाल करें। इसे किसी के साथ साझा न करें। अगर आपने कोड नहीं माँगा था तो इस ईमेल को अनदेखा करें।",
        ),
        Purpose::TeamName(_) => (
            "Chausar shared workspace naming code / चौसर की साझा कार्यस्थल नामकरण पुष्टि",
            "Use this code within 10 minutes and before the offer expires, on the same team device that requested it. Keep the code to yourself. You can ignore this message if you did not request it.\n\nइस कोड को उसी टीम डिवाइस पर डालें जहाँ आपने इसे माँगा था। इसे 10 मिनट के भीतर और प्रस्ताव समाप्त होने से पहले डालें। कोड किसी से साझा न करें। अगर आपने कोड नहीं माँगा था तो इस ईमेल को अनदेखा करें।",
        ),
        Purpose::Delete(_) => (
            "Chausar account deletion code / चौसर खाता मिटाने का कोड",
            "Only use this code to permanently delete your email account on the Chausar server where you requested it. It expires in 10 minutes. Never share it. If you did not request deletion, ignore this email.\n\nइस कोड का इस्तेमाल सिर्फ़ उसी चौसर सर्वर पर अपना ईमेल खाता हमेशा के लिए मिटाने के लिए करें जहाँ आपने इसे माँगा था। यह 10 मिनट में समाप्त हो जाएगा। इसे किसी के साथ साझा न करें। अगर आपने खाता मिटाने के लिए नहीं कहा था तो इस ईमेल को अनदेखा करें।",
        ),
    };
    let request = post(c, "https://api.resend.com/emails")?
        .bearer_auth(&service.resend_key)
        .header("Idempotency-Key", id)
        .json(&json!({
            "from":service.sender, "to":[email], "subject":subject,
            "text":format!("{}\n\n{instructions}",code.expose())
        }));
    c.external(
        purpose.operation(),
        &format!("mail:{id}"),
        "Send a one-time email code",
        json!({}),
        || async {
            if let Err(error) = before_send() {
                return Dispatch::Rejected(error);
            }
            match request.send().await {
                Ok(reply) if reply.status().is_client_error() => Dispatch::Rejected(Error::unavailable(
                    "Resend refused the email. Check the sender and key on this computer.",
                )),
                Ok(reply) if reply.status().is_success() => {
                    if let Ok(v) = reply.json::<Value>().await
                        && v["id"].as_str().is_some_and(|s| !s.is_empty())
                    {
                        return Dispatch::Confirmed(json!({"accepted":true}));
                    }
                    Dispatch::Unknown("Email delivery was not confirmed.".into())
                }
                _ => Dispatch::Unknown("Email delivery was not confirmed.".into()),
            }
        },
    )
    .await?;
    Ok(())
}
