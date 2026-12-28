//! Deliberately project fields instead of serializing full agent profiles or engine settings.
//! The same name can mean a different skill in each workspace.

use super::archive::{FORMAT, LANGUAGE, MAX_BYTES, Manifest, Profile, Skill, too_large};
use super::{InstanceAgents, InstanceExport, guidance};
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{Result, base};
use std::collections::BTreeMap;

fn current(db: &Connection, ws: &str, id: &str) -> Result<Option<Skill>> {
    let mut query = db.prepare_cached(
        "SELECT s.name, v.description, v.body, v.files FROM skills s
         JOIN skill_versions v ON v.skill_id=s.id AND v.workspace_id=s.workspace_id
         WHERE s.workspace_id=? AND s.id=? AND s.state='active' AND v.state='current'
           AND trim(s.origin) NOT LIKE 'playbook:%' AND length(CAST(v.files AS BLOB))<=2000000",
    )?;
    Ok(query
        .query_row([ws, id], |r| {
            Ok(Skill {
                name: r.get(0)?,
                description: r.get(1)?,
                body: r.get(2)?,
                files: chausar_kernel::json_col(r, "files")?,
            })
        })
        .optional()?)
}

pub(super) fn collect(db: &Connection, bridge: &InstanceAgents, input: &InstanceExport) -> Result<Manifest> {
    let mut doc = Manifest {
        format: FORMAT.into(),
        version: 1,
        agents: vec![],
        skills: vec![],
        browser_language: None,
        server_guidance: None,
        skipped: 0,
    };
    if input.include_settings
        && let Some(language) = base::setting(db, LANGUAGE)?
    {
        if let Some(value @ ("hi" | "en" | "system")) = language.as_str() {
            doc.browser_language = Some(value.to_owned());
        } else {
            doc.skipped += 1;
        }
    }
    if input.include_guidance
        && let Some(saved) = guidance::read(db)?
    {
        if saved.shared.valid(bridge) {
            // Keep the original wire format for every ZIP without the new preference.
            doc.version = 2;
            doc.server_guidance = Some(saved.shared);
        } else if !saved.shared.blank() {
            doc.skipped += 1;
        }
    }
    let mut query = db.prepare(
        "SELECT a.workspace_id, a.name, a.profile->>'role', a.profile->>'description',
                a.profile->>'instructions', a.profile->>'personality', a.profile->>'$.avatar.icon',
                a.profile->>'$.avatar.color', a.profile->>'chat_color', a.profile->'skills' AS assigned
         FROM agents a JOIN workspaces w ON a.workspace_id=w.id
         WHERE a.lead=0 AND a.state IN ('active','paused') AND w.state='active'
           AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=w.id)
         ORDER BY w.id, a.position, a.id",
    )?;
    let mut rows = query.query([])?;
    let mut skills = BTreeMap::new();
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        let ws: String = row.get(0)?;
        let mut agent = Profile {
            name: row.get(1)?,
            role: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            description: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            instructions: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            personality: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            icon: row.get(6)?,
            color: row.get(7)?,
            chat_color: row.get(8)?,
            skills: vec![],
        };
        let assigned: Vec<String> = row
            .get::<_, Option<String>>("assigned")?
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or_default();
        if !agent.valid(bridge) || assigned.len() > 64 {
            doc.skipped += 1;
            continue;
        }
        for id in assigned {
            if id == "@none" {
                continue;
            }
            let index = match skills.entry((ws.clone(), id.clone())) {
                std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let index = if let Some(skill) = current(db, &ws, &id)?.filter(|s| s.valid(bridge)) {
                        if doc.skills.len() >= 500 {
                            return Err(too_large());
                        }
                        let index = doc.skills.len() as u16;
                        bytes += serde_json::to_vec(&skill)?.len();
                        doc.skills.push(skill);
                        Some(index)
                    } else {
                        doc.skipped += 1;
                        None
                    };
                    *e.insert(index)
                }
            };
            if let Some(i) = index
                && !agent.skills.contains(&i)
            {
                agent.skills.push(i);
            }
        }
        bytes += serde_json::to_vec(&agent)?.len();
        if doc.agents.len() >= 500 || bytes > MAX_BYTES {
            return Err(too_large());
        }
        doc.agents.push(agent);
    }
    Ok(doc)
}
