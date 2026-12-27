//! Einrichtung des MCP-Servers in KI-Agenten. Erkennung, Befehle und Texte stehen im Kern.
use crate::app::{App, lock};
use anyhow::Result;
use mittagsband_core::{
    agents::{Action, Client, PRIVACY, Plan, Setup, Status},
    application::Error,
    context::Context,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Agents {
    pub clients: Vec<Status>,
    pub privacy: &'static str,
}

impl App {
    fn setup(&self) -> Result<Setup> {
        if self.is_example() {
            // Der Ordner wird beim Schließen gelöscht.
            return Err(Error::new(
                "invalid",
                "Mit Beispieldaten lassen sich keine KI-Agenten einrichten.",
            )
            .into());
        }
        Setup::new(&self.service.directory)
    }

    pub fn agents(&self) -> Result<Agents> {
        let (setup, ctx) = (self.setup()?, Context::background());
        let clients = Client::ALL.map(|client| setup.status(&ctx, client));
        Ok(Agents {
            clients: clients.into_iter().collect::<Result<_>>()?,
            privacy: PRIVACY,
        })
    }

    /// Ändert noch nichts. Der Plan bleibt hier: Die Oberfläche kann keine Befehle vorgeben.
    pub fn plan_agent(&self, client: Client, action: Action) -> Result<Plan> {
        let plan = self.setup()?;
        let plan = plan.prepare(&Context::background(), client, action, None)?;
        *lock(&self.agent_plan) = Some(plan.clone());
        Ok(plan)
    }

    /// Führt den zuletzt gezeigten Plan aus.
    pub fn apply_agent(&self) -> Result<Agents> {
        let setup = self.setup()?;
        let plan = lock(&self.agent_plan).take();
        let plan = plan.ok_or_else(|| Error::new("conflict", "Bitte noch einmal beginnen."))?;
        {
            // Beim Beenden bricht das Programm ab und wartet, bis der Eintrag wieder vollständig ist.
            let _writing = lock(&self.writing);
            self.exclusively(|ctx| setup.apply(ctx, &plan))?;
        }
        self.agents()
    }
}
