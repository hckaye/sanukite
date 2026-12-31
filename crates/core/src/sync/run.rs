use crate::{Result, Value, ensure, field, json, t};
use anyhow::Context;
use sanukite_transport::TransferBudget;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

static ACTIVE: LazyLock<Mutex<HashMap<Uuid, TransferBudget>>> = LazyLock::new(Default::default);

pub(super) struct Run {
    id: Option<Uuid>,
    pub budget: TransferBudget,
    pub background: bool,
}

impl Run {
    pub fn start(request: &Value) -> Result<Self> {
        let id = request
            .get("syncId")
            .map(|_| Uuid::parse_str(field(request, "syncId")?).context(t("Invalid sync ID.")))
            .transpose()?;
        let deadline = if let Some(value) = request.get("deadlineMs") {
            let expires = value.as_u64().context(t("Invalid deadline."))?;
            let remaining = Duration::from_millis(expires)
                .checked_sub(SystemTime::now().duration_since(UNIX_EPOCH)?)
                .context(t("Sync stopped."))?;
            Some(
                Instant::now()
                    .checked_add(remaining)
                    .context(t("Invalid deadline."))?,
            )
        } else {
            None
        };
        let budget = TransferBudget::until(deadline);
        if let Some(id) = id {
            let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
            ensure!(!active.contains_key(&id), t("Sync in progress."));
            active.insert(id, budget.clone());
        }
        Ok(Self {
            id,
            budget,
            background: request["background"] == true,
        })
    }

    pub fn check(&self) -> Result<()> {
        ensure!(
            self.budget.remaining(Duration::MAX).is_some(),
            t("Sync stopped.")
        );
        Ok(())
    }

    pub fn check_change(&self, deleting: bool) -> Result<()> {
        self.check()?;
        ensure!(
            !self.background || !deleting,
            t("Open the vault to continue syncing.")
        );
        Ok(())
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
    }
}

pub(crate) fn cancel(request: &Value) -> Result<Value> {
    let id = Uuid::parse_str(field(request, "syncId")?).context(t("Invalid sync ID."))?;
    let active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(budget) = active.get(&id) {
        budget.cancel();
        return Ok(json!(true));
    }
    Ok(json!(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_only_the_matching_run_and_releases_its_id() {
        let request = json!({"syncId":Uuid::new_v4().to_string()});
        let first = Run::start(&request).unwrap();
        let second =
            Run::start(&json!({"syncId":Uuid::new_v4().to_string(),"background":true})).unwrap();
        assert!(Run::start(&request).is_err());
        let network = first.budget.clone();
        assert_eq!(cancel(&request).unwrap(), true);
        assert!(first.check().is_err());
        assert!(network.remaining(Duration::from_secs(90)).is_none());
        assert!(second.check().is_ok());
        assert!(second.check_change(true).is_err());
        drop(first);
        assert_eq!(cancel(&request).unwrap(), false);
        assert!(Run::start(&request).unwrap().check().is_ok());
        assert!(Run::start(&json!({"deadlineMs":1})).is_err());
    }
}
