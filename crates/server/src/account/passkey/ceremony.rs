use super::{BoundIntent, Error, Intent, Result, WINDOW, no_passkey, proof_required, stale, store};
use chausar_kernel::rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;
use webauthn_rs::prelude::{
    AuthenticationResult, Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Url, Webauthn, WebauthnBuilder,
};

pub(super) enum Phase {
    Waiting(Box<Step>),
    Ready(Verified),
    Rejected,
}

pub(super) enum Verified {
    Asserted(AuthenticationResult),
    Registered { passkey: Box<Passkey>, proof: Option<AuthenticationResult> },
    Email,
}

pub(super) struct Step {
    server: Webauthn,
    origin: String,
    handle: Uuid,
    pub options: BrowserOptions,
    kind: Kind,
}

enum Kind {
    Authenticate { state: PasskeyAuthentication, next: Option<Box<Step>> },
    Register { state: PasskeyRegistration, proof: Option<AuthenticationResult> },
}

#[derive(Serialize)]
pub(super) struct BrowserOptions {
    pub request: Uuid,
    create: bool,
    public_key: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BrowserReply {
    pub request: Uuid,
    credential: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientContext {
    origin: String,
    #[serde(default)]
    cross_origin: bool,
    top_origin: Option<String>,
}

fn quiet<T>(f: impl FnOnce() -> T) -> T {
    // The library's trace output can contain ceremony state and browser responses.
    tracing::dispatcher::with_default(&tracing::Dispatch::none(), f)
}

pub(super) fn prepare(binding: &BoundIntent, db: &Connection, origin: &str) -> Result<Phase> {
    let url = Url::parse(origin).map_err(|_| Error::internal("could not start WebAuthn"))?;
    let server = WebauthnBuilder::new("localhost", &url)
        .and_then(|b| b.rp_name("Chausar").timeout(WINDOW).build())
        .map_err(|_| Error::internal("could not configure WebAuthn"))?;
    let keys = binding.credentials(db)?;
    let mut next = None;
    let except = match &binding.intent {
        Intent::SignIn { .. } => None,
        Intent::Enroll { .. } => {
            if keys.len() >= store::LIMIT {
                return Err(Error::conflict("Remove a passkey before adding another."));
            }
            if keys.is_empty() && !binding.email_proof {
                return Err(proof_required());
            }
            let excluded = keys.iter().map(|(_, k)| k.cred_id().clone()).collect();
            let (options, state) = quiet(|| {
                server.start_passkey_registration(
                    binding.handle,
                    &binding.email,
                    &binding.email,
                    Some(excluded),
                )
            })
            .map_err(|_| Error::internal("could not start passkey registration"))?;
            let registration = Box::new(Step {
                server: server.clone(),
                origin: origin.into(),
                handle: binding.handle,
                options: BrowserOptions {
                    request: Uuid::new_v4(),
                    create: true,
                    public_key: serde_json::to_value(options.public_key)?,
                },
                kind: Kind::Register { state, proof: None },
            });
            if binding.email_proof {
                return Ok(Phase::Waiting(registration));
            }
            next = Some(registration);
            None
        }
        Intent::Remove { id, .. } => {
            if !keys.iter().any(|(key_id, _)| key_id == id) {
                return Err(stale());
            }
            if binding.email_proof {
                return Ok(Phase::Ready(Verified::Email));
            }
            Some(id.as_str())
        }
    };
    let allowed: Vec<_> =
        keys.into_iter().filter(|(id, _)| Some(id.as_str()) != except).map(|(_, key)| key).collect();
    if allowed.is_empty() {
        return Err(if matches!(binding.intent, Intent::SignIn { .. }) {
            no_passkey()
        } else {
            proof_required()
        });
    }
    let (options, state) = quiet(|| server.start_passkey_authentication(&allowed))
        .map_err(|_| Error::internal("could not start passkey authentication"))?;
    Ok(Phase::Waiting(Box::new(Step {
        server,
        origin: origin.into(),
        handle: binding.handle,
        options: BrowserOptions {
            request: Uuid::new_v4(),
            create: false,
            public_key: serde_json::to_value(options.public_key)?,
        },
        kind: Kind::Authenticate { state, next },
    })))
}

impl Step {
    fn client_context(origin: &str, data: &[u8]) -> bool {
        // Also require a top-level ceremony for assertions. The signed bytes still
        // go through the library's origin, challenge, RP ID and signature checks.
        serde_json::from_slice::<ClientContext>(data).is_ok_and(|c| {
            c.origin == origin && !c.cross_origin && c.top_origin.is_none_or(|top| top == origin)
        })
    }

    pub fn accept(self, reply: BrowserReply) -> Option<Phase> {
        match self.kind {
            Kind::Register { state, proof } => {
                let credential: RegisterPublicKeyCredential =
                    serde_json::from_value(reply.credential).ok()?;
                if credential.type_ != "public-key"
                    || !Self::client_context(&self.origin, &credential.response.client_data_json)
                {
                    return None;
                }
                let passkey = quiet(|| self.server.finish_passkey_registration(&credential, &state)).ok()?;
                Some(Phase::Ready(Verified::Registered { passkey: Box::new(passkey), proof }))
            }
            Kind::Authenticate { state, next } => {
                let credential: PublicKeyCredential = serde_json::from_value(reply.credential).ok()?;
                if credential.type_ != "public-key"
                    || !Self::client_context(&self.origin, &credential.response.client_data_json)
                    || credential.get_user_unique_id().is_some_and(|id| id != self.handle.as_bytes())
                {
                    return None;
                }
                let proof = quiet(|| self.server.finish_passkey_authentication(&credential, &state)).ok()?;
                if !proof.user_verified() {
                    return None;
                }
                if let Some(mut next) = next {
                    let Kind::Register { proof: slot, .. } = &mut next.kind else { return None };
                    *slot = Some(proof);
                    Some(Phase::Waiting(next))
                } else {
                    Some(Phase::Ready(Verified::Asserted(proof)))
                }
            }
        }
    }
}
