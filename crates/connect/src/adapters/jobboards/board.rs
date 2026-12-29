//! Resolve a board from the employer's published address. Never turn a
//! company display name or a search query into several possible addresses.
use super::*;
use url::Url;

fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && !s.contains("..")
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.ends_with(|c: char| c.is_ascii_alphanumeric())
        && s.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '-' | '_' | '.'))
}

fn invalid() -> Error {
    Error::invalid("The board name or address does not match this source.").recovery(
        "Use the exact public board link from the employer’s careers page. Do not guess another name.",
    )
}

pub(super) fn company(i: &List) -> Result<String> {
    let name = if let Some(address) = &i.url {
        let u = Url::parse(address).map_err(|_| invalid())?;
        if u.scheme() != "https" || u.port().is_some() || !u.username().is_empty() || u.password().is_some() {
            return Err(invalid());
        }
        let mut path = u.path_segments().ok_or_else(invalid)?;
        let first = path.next().unwrap_or_default();
        let slug = match (i.source.as_str(), u.host_str().unwrap_or_default()) {
            ("greenhouse", "boards.greenhouse.io" | "job-boards.greenhouse.io") if first == "embed" => u
                .query_pairs()
                .find(|(key, _)| key == "for")
                .map(|(_, name)| name.into_owned())
                .ok_or_else(invalid)?,
            ("greenhouse", "boards-api.greenhouse.io") if first == "v1" && path.next() == Some("boards") => {
                path.next().ok_or_else(invalid)?.into()
            }
            ("greenhouse", "boards.greenhouse.io" | "job-boards.greenhouse.io")
            | ("lever", "jobs.lever.co")
            | ("ashby", "jobs.ashbyhq.com")
            | ("smartrecruiters", "jobs.smartrecruiters.com" | "careers.smartrecruiters.com") => first.into(),
            ("workable", "apply.workable.com") if first != "j" => first.into(),
            ("recruitee", host) => host.strip_suffix(".recruitee.com").ok_or_else(invalid)?.into(),
            _ => return Err(invalid()),
        };
        if i.company.as_ref().is_some_and(|co| co != &slug) {
            return Err(invalid());
        }
        slug
    } else {
        i.company.clone().ok_or_else(|| {
            Error::invalid("Give the company's board name.")
                .recovery("Copy the public board link from the employer’s careers page, or ask for the link.")
        })?
    };
    if !valid(&name)
        || name.len() > 40
        || name.chars().filter(char::is_ascii_digit).count() > 6
        || name.split(['-', '_', '.']).filter(|w| !w.is_empty()).count() > 4
        || (i.source == "recruitee" && name.contains(['.', '_']))
    {
        return Err(invalid());
    }
    Ok(name)
}

pub(super) fn workday(i: &List) -> Result<(String, String, String)> {
    let address = i.url.as_deref().ok_or_else(|| {
        Error::invalid("Give the Workday careers address.")
            .recovery("Copy the public board link from the employer’s careers page, or ask for the link.")
    })?;
    let u = Url::parse(address).map_err(|_| invalid())?;
    let host_name = u.host_str().unwrap_or_default();
    if !workday_host(&u) {
        return Err(Error::new(
            Code::Denied,
            format!("{host_name} is not a Workday address, so nothing was sent there."),
        )
        .recovery("Give the company's careers address on myworkdayjobs.com."));
    }
    let tenant = host_name.split('.').next().ok_or_else(invalid)?;
    let mut parts = u.path_segments().ok_or_else(invalid)?.filter(|p| !p.is_empty());
    let mut site = parts.next().ok_or_else(invalid)?;
    if site.len() == 5 && site.as_bytes()[2] == b'-' {
        site = parts.next().ok_or_else(invalid)?;
    }
    if site == "recruiting" && parts.next() == Some(tenant) {
        site = parts.next().ok_or_else(invalid)?;
    }
    if !valid(site) || matches!(site, "job" | "recruiting" | "wday") {
        return Err(invalid());
    }
    Ok((host_name.into(), tenant.into(), site.into()))
}

pub(super) fn unreadable() -> Error {
    Error::unavailable("The board did not return a readable list of jobs.")
        .recovery("Check the employer’s public listings. Availability is unknown.")
}

pub(super) fn problem(e: Error) -> Error {
    match e.code {
        Code::NotFound => Error::new(Code::NotFound, "This public job board could not be found.").recovery(
            "Use the exact public board link from the employer’s careers page. Do not guess another name.",
        ),
        Code::AuthRequired | Code::Denied | Code::BudgetExceeded
            if e.data.as_ref().is_some_and(|d| d["connector"] == "jobboards") =>
        {
            Error::new(Code::Denied, "The board refused public access.")
                .recovery("Check the employer’s public listings. Availability is unknown.")
        }
        _ => e,
    }
}
