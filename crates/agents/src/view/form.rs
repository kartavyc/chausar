//! A saved form combines user input with fixed arguments. Never drop individual fields:
//! doing so could leave a hidden default in charge of a different action.
use super::{FieldKind, FormField, Press};
use chausar_kernel::{Error, Result};
use serde_json::Value;
use std::collections::HashSet;

fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    if ["पासवर्ड", "ओटीपी", "गुप्त कुंजी", "कार्ड नंबर", "सीवीवी"].iter().any(|s| lower.contains(s))
    {
        return true;
    }
    let words = lower.split(|c: char| !c.is_alphanumeric());
    if words.clone().any(|word| matches!(word, "otp" | "cvv" | "cvc" | "token")) {
        return true;
    }
    let joined = words.collect::<String>();
    [
        "password",
        "passwd",
        "passcode",
        "passphrase",
        "onetimecode",
        "verificationcode",
        "loginpin",
        "bankpin",
        "cardpin",
        "atmpin",
        "upipin",
        "pincodefor",
        "cardnumber",
        "creditcard",
        "debitcard",
        "apikey",
        "accesstoken",
        "authtoken",
        "refreshtoken",
        "privatekey",
        "accesskey",
        "secret",
        "recoveryphrase",
        "seedphrase",
        "otpcode",
        "enterotp",
        "yourotp",
    ]
    .iter()
    .any(|term| joined.contains(term))
        || matches!(joined.as_str(), "otp" | "cvv" | "cvc" | "pin")
}

fn valid_default(f: &FormField) -> bool {
    let Some(v) = f.value.as_ref().filter(|x| !x.is_null()) else { return true };
    let choice = |x: &Value| x.as_str().is_some_and(|s| f.options.iter().any(|o| o == s));
    match f.kind {
        FieldKind::Checkbox => v.is_boolean(),
        FieldKind::Number => {
            v.is_number()
                || v.as_str()
                    .is_some_and(|s| s.trim().is_empty() || s.trim().parse::<f64>().is_ok_and(f64::is_finite))
        }
        FieldKind::Select => v == "" || choice(v),
        FieldKind::MultiSelect => v.as_array().is_some_and(|a| a.iter().all(choice)),
        _ => v.is_string() || v.is_number(),
    }
}

pub(super) fn check(fields: &[FormField], submit: &Press, label: &str) -> Result<()> {
    if fields.is_empty() || fields.len() > 50 {
        return Err(Error::invalid("A form needs between 1 and 50 fields."));
    }
    let sensitive_field = |f: &FormField| {
        sensitive(&f.label)
            || sensitive(&f.name)
            || f.hint.as_deref().is_some_and(sensitive)
            || f.options.iter().any(|o| sensitive(o))
            || f.value.as_ref().is_some_and(|v| match v {
                Value::Array(a) => a.iter().filter_map(Value::as_str).any(sensitive),
                _ => v.as_str().is_some_and(sensitive),
            })
    };
    if sensitive(label) || fields.iter().any(sensitive_field) {
        return Err(Error::invalid(
            "Chat saves forms. Use Connections for passwords, keys and sign-in codes.",
        ));
    }
    let invalid = || Error::invalid("This form has conflicting or invalid fields. Ask for a new form.");
    if label.trim().is_empty() || !(submit.input.is_object() || submit.input.is_null()) {
        return Err(invalid());
    }
    let mut names = HashSet::new();
    if let Some(input) = submit.input.as_object() {
        names.extend(input.keys().map(|k| k.trim().to_lowercase()));
    }
    for f in fields {
        let name = f.name.trim().to_lowercase();
        if name.is_empty()
            || f.name.trim() != f.name
            || f.label.trim().is_empty()
            || matches!(name.as_str(), "__proto__" | "prototype" | "constructor")
            || !names.insert(name)
            || !valid_default(f)
        {
            return Err(invalid());
        }
        if matches!(f.kind, FieldKind::Select | FieldKind::MultiSelect) {
            let mut choices = HashSet::new();
            if f.options.is_empty()
                || f.options.iter().any(|s| s.trim().is_empty() || !choices.insert(s.trim()))
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
