use super::{Application, Pack};
use crate::machines::{ApplicationState, OpportunityState, RoleState};
use crate::opportunities::Opportunity;
use crate::roles::{self, Role};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VacancyVersion {
    pub id: String,
    pub revision: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VacancyProblem {
    Changed,
    Unavailable,
    Choice,
}

impl VacancyProblem {
    pub(crate) fn error(self) -> Error {
        match self {
            Self::Changed => Error::conflict("The job posting changed after this application was prepared.")
                .recovery("Review the current posting and prepare the application again."),
            Self::Unavailable => Error::conflict("This job is no longer open for applications."),
            Self::Choice => Error::conflict("The candidate has not chosen this role."),
        }
    }
}

pub(super) fn chosen(o: &Opportunity) -> bool {
    matches!(o.state, OpportunityState::Accepted | OpportunityState::Working | OpportunityState::Replied)
}

pub(super) fn current(db: &Connection, o: &Opportunity) -> Result<Option<Role>> {
    o.role_id.as_deref().map(|id| roles::get(db, id)).transpose()
}

pub(super) fn version(role: &Role) -> VacancyVersion {
    VacancyVersion { id: role.id.clone(), revision: role.revision }
}

fn problem(o: &Opportunity, role: Option<&Role>, pack: &Pack) -> Option<VacancyProblem> {
    if role.is_some_and(|r| r.state != RoleState::Open) {
        Some(VacancyProblem::Unavailable)
    } else if !chosen(o) {
        Some(VacancyProblem::Choice)
    } else if let Some(r) = role {
        (pack.vacancy.as_ref().is_none_or(|v| v.id != r.id || v.revision != r.revision)
            || pack.title != r.title
            || pack.company != r.company
            || pack.link.as_ref() != Some(&r.url))
        .then_some(VacancyProblem::Changed)
    } else {
        (pack.vacancy.is_some() || pack.title != o.title || pack.company != o.company || pack.link != o.url)
            .then_some(VacancyProblem::Changed)
    }
}

pub(super) fn inspect(db: &Connection, mut a: Application) -> Result<Application> {
    if matches!(
        a.state,
        ApplicationState::Ready
            | ApplicationState::Approved
            | ApplicationState::HandedOver
            | ApplicationState::Submitting
    ) {
        let o = crate::opportunities::get(db, &a.opportunity_id)?;
        a.vacancy_problem = problem(&o, current(db, &o)?.as_ref(), &a.pack);
    }
    Ok(a)
}

/// Check at review and again at dispatch. The pack and its approval stay on record even when stale.
pub(super) fn require(db: &Connection, a: &Application) -> Result<()> {
    if let Some(p) = a.vacancy_problem {
        return Err(p.error());
    }
    crate::conflicts::clear_of(db, &a.opportunity_id)
}
