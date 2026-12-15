use super::*;

pub struct Delegation {
    pub access: AccessBinding,
    pub request_id: Uuid,
    pub model: String,
    pub ttl_seconds: u64,
    pub max_requests: u32,
    pub max_output_tokens: u32,
    pub total_output_tokens: u32,
}

impl ApprovalStore {
    /// Only a root grant can delegate. Children are stored separately so older brokers
    /// cannot mistake them for independent grants and skip the shared budget.
    pub fn broker_delegate(
        &self,
        project: &str,
        root: &str,
        parent_id: &str,
        limits: Delegation,
    ) -> Result<Grant> {
        let tx = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        initialise_schema(&tx)?;
        let parent = check_grant(
            &tx,
            project,
            root,
            parent_id,
            &limits.model,
            limits.max_output_tokens,
        )?;
        if !(1..=86400).contains(&limits.ttl_seconds) {
            return Err(unavailable());
        }
        let expires = now_ms()?
            .checked_add((limits.ttl_seconds * 1000) as i64)
            .ok_or_else(unavailable)?;
        if parent.parent_id.is_some()
            || limits.request_id.is_nil()
            || expires > parent.expires_at_ms
            || limits.max_requests == 0
            || limits.max_requests > parent.max_requests.saturating_sub(parent.requests)
            || limits.total_output_tokens < limits.max_output_tokens
            || limits.total_output_tokens
                > parent
                    .total_output_tokens
                    .saturating_sub(parent.reserved_output_tokens)
        {
            return Err(unavailable());
        }
        let id = Uuid::new_v4().to_string();
        // A pre-upgrade broker cannot see these rows and skip the online check.
        let binding = limits.access;
        tx.execute(
            "INSERT INTO broker_online_delegations
             (id,parent_id,request_id,model,expires_at_ms,max_requests,max_output_tokens,total_output_tokens,
              issuer,subject,organisation,environment)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                id, parent_id, limits.request_id.to_string(), limits.model,
                expires, limits.max_requests, limits.max_output_tokens, limits.total_output_tokens,
                binding.issuer, binding.subject, binding.organisation, binding.environment
            ],
        )?;
        let grant = check_grant(&tx, project, root, &id, &limits.model, 1)?;
        tx.commit()?;
        Ok(grant)
    }
}

const CHILD_COLUMNS: &str = "id, request_id, model, expires_at_ms, revoked, max_requests,
    requests, max_output_tokens, total_output_tokens, reserved_output_tokens";

pub(super) fn children(db: &Connection, parent: &Grant) -> Result<Vec<Grant>> {
    let mut statement = db.prepare(&format!(
        "SELECT {CHILD_COLUMNS} FROM broker_online_delegations WHERE parent_id=?1
         UNION ALL SELECT {CHILD_COLUMNS} FROM broker_delegations WHERE parent_id=?1 ORDER BY id"
    ))?;
    let rows = statement.query_map([&parent.id], |row| child(parent, row))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn child(parent: &Grant, row: &Row<'_>) -> rusqlite::Result<Grant> {
    Ok(Grant {
        id: row.get(0)?,
        parent_id: Some(parent.id.clone()),
        access_request_id: Some(row.get(1)?),
        models: vec![row.get(2)?],
        expires_at_ms: row.get(3)?,
        revoked: parent.revoked || row.get(4)?,
        max_requests: row.get(5)?,
        requests: row.get(6)?,
        max_output_tokens: row.get(7)?,
        total_output_tokens: row.get(8)?,
        reserved_output_tokens: row.get(9)?,
        ..parent.clone()
    })
}

pub(super) fn resolve(db: &Connection, parent: Grant, id: &str) -> Result<Grant> {
    if parent.id == id {
        return Ok(parent);
    }
    Ok(db.query_row(
        &format!(
            "SELECT {CHILD_COLUMNS} FROM broker_online_delegations WHERE id=?1 AND parent_id=?2"
        ),
        params![id, parent.id],
        |row| child(&parent, row),
    )?)
}
