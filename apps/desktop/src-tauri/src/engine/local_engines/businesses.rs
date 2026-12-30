//! A server is a home. A business is one workspace in that home. Only the
//! selected workspace is offered to the private member window.
use super::{Result, Running, catalog::label};
use serde::Serialize;
use serde_json::json;

#[derive(Serialize)]
pub(super) struct Room {
    pub id: String,
    name: String,
    business: bool,
}

impl Running {
    pub fn rooms(&mut self) -> Result<Vec<Room>> {
        let list = self.process.post("/api/op/workspaces.list", json!({})).ok_or("rooms")?;
        list.as_array()
            .ok_or("rooms")?
            .iter()
            .filter(|r| r["state"] == "active")
            .map(|r| {
                Ok(Room {
                    id: r["id"].as_str().ok_or("rooms")?.into(),
                    name: r["name"].as_str().ok_or("rooms")?.into(),
                    business: r["kind"] == "business",
                })
            })
            .collect()
    }

    pub fn business(&mut self, input: &str, language: &str) -> Result<()> {
        let name = label(input)?;
        if name.is_empty() || !matches!(language, "en" | "hi") {
            return Err("name");
        }
        if self.rooms()?.iter().any(|r| label(&r.name).is_ok_and(|v| v.to_lowercase() == name.to_lowercase()))
        {
            return Err("duplicate");
        }
        let made = self
            .process
            .post("/api/op/workspaces.create", json!({"name":name,"kind":"business","language":language}))
            .ok_or("business")?;
        if made["name"] != name || made["kind"] != "business" || made["state"] != "active" {
            return Err("business");
        }
        Ok(())
    }
}
