//! Every SQL statement this module runs: one impl Store, three reads and
//! six writes.
//!
//! The reads are the lists the overview and the model page load once; the
//! writes are the admin routes, which validate in input.rs before they get
//! here and then re-read what they stored (ADR-031: a desktop window has no
//! live state to echo).

use super::*;

impl Store {
    /// One endpoint by id, `None` when the id names nothing.
    pub fn get_provider(&self, provider_id: &str) -> rusqlite::Result<Option<Provider>> {
        self.conn
            .query_row(
                "SELECT p.provider_id, p.name, p.protocol, p.base_url, p.rpm_limit,
                        (SELECT COUNT(*) FROM models m WHERE m.provider_id = p.provider_id),
                        p.created_at, p.updated_at
                 FROM providers p
                 WHERE p.provider_id = ?1",
                [provider_id],
                provider_from_row,
            )
            .optional()
    }
    /// How many models point at this endpoint. The delete route refuses while this
    /// is above zero instead of cascading the models into nothing.
    pub fn provider_model_count(&self, provider_id: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT COUNT(*) FROM models WHERE provider_id = ?1",
            [provider_id],
            |row| row.get(0),
        )
    }
    /// The stored key's length, for the form's "already configured (N chars)"
    /// line. The key itself is never read: the window has no password field, and a
    /// screenshot of it would be a leaked credential (the reason ADR-025 gives for
    /// the web-backend panels).
    pub fn provider_api_key_length(&self, provider_id: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT length(api_key) FROM providers WHERE provider_id = ?1",
                [provider_id],
                |row| row.get(0),
            )
            .optional()
    }
    /// The stored key itself, for the executor that has to send it as a bearer
    /// credential. The admin pages use `provider_api_key_length` instead: they only
    /// display it, and reading a secret into the window is a needless leak.
    pub fn provider_api_key(&self, provider_id: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT api_key FROM providers WHERE provider_id = ?1",
                [provider_id],
                |row| row.get(0),
            )
            .optional()
    }
    /// One model by id, with the endpoint it resolves to.
    pub fn get_model(&self, model_id: &str) -> rusqlite::Result<Option<Model>> {
        self.conn
            .query_row(
                "SELECT m.model_id, m.name, m.provider_id, p.name AS provider_name,
                        p.protocol AS protocol, p.base_url AS base_url,
                        m.supports_tool_calls, m.supports_image_input, m.thinking_mode,
                        m.max_input_tokens, m.max_output_tokens, m.created_at, m.updated_at
                 FROM models m
                 LEFT JOIN providers p ON p.provider_id = m.provider_id
                 WHERE m.model_id = ?1",
                [model_id],
                model_from_row,
            )
            .optional()
    }
    /// One endpoint, one budget: refuse a second row for the same protocol + URL.
    ///
    /// The limiter is keyed by exactly that pair, so two rows would overwrite each
    /// other and the operator would have no way to tell which one is in force.
    fn ensure_endpoint_is_free(
        &self,
        protocol: &str,
        base_url: &str,
        ignore: Option<&str>,
    ) -> Result<(), LlmWriteError> {
        let key = bucket_key(protocol, base_url);
        for existing in self.list_providers()? {
            if ignore == Some(existing.provider_id.as_str()) {
                continue;
            }
            if bucket_key(&existing.protocol, &existing.base_url) == key {
                // A 400, not a 409: the source refuses this as a bad request, and
                // only the delete route's "still has models" is a conflict.
                return Err(LlmWriteError::Rejected(format!(
                    "Provider '{}' already uses this endpoint; one endpoint has one request budget.",
                    existing.name
                )));
            }
        }
        Ok(())
    }
    /// `_require_provider`: a model whose endpoint does not exist cannot be built,
    /// so the reference is refused at write time.
    fn require_provider(&self, provider_id: &str) -> Result<(), LlmWriteError> {
        if self.get_provider(provider_id)?.is_none() {
            return Err(LlmWriteError::Rejected(format!(
                "Unknown provider '{provider_id}'."
            )));
        }
        Ok(())
    }
    /// `POST /api/providers`. Both stamps are the same string: one insert, one
    /// clock reading.
    pub fn create_provider(&self, input: ProviderInput) -> Result<Provider, LlmWriteError> {
        check_provider_input(&input)?;
        let protocol = resolve_protocol(&input.protocol)?;
        let base_url = input.base_url.trim().to_string();
        check_endpoint(&protocol, &base_url, input.rpm_limit)?;
        self.ensure_endpoint_is_free(&protocol, &base_url, None)?;
        let provider_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO providers (provider_id, name, protocol, base_url, api_key,
                rpm_limit, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![
                provider_id,
                input.name,
                protocol,
                base_url,
                input.api_key,
                input.rpm_limit,
                now,
            ],
        )?;
        Ok(self
            .get_provider(&provider_id)?
            .expect("the row was just inserted"))
    }
    /// `PUT /api/providers/{id}`.
    ///
    /// The schema runs before the lookup (FastAPI validates the body first), so an
    /// unknown id with an over-long name is a 422, not a 404.
    pub fn update_provider(
        &self,
        provider_id: &str,
        patch: ProviderPatch,
    ) -> Result<Provider, LlmWriteError> {
        check_provider_patch(&patch)?;
        let current = self
            .get_provider(provider_id)?
            .ok_or_else(|| LlmWriteError::NotFound("Provider not found.".to_string()))?;
        // `_protocol(changes.get("protocol", current.protocol))`: an explicit `null`
        // resolves to the default, which is what `canonicalize(None)` answers.
        let raw_protocol = match &patch.protocol {
            Patch::Unset => current.protocol.clone(),
            Patch::Null => String::new(),
            Patch::Value(text) => text.clone(),
        };
        let protocol = resolve_protocol(&raw_protocol)?;
        // `_base_url`: `str(raw or "").strip()`, so `null` clears the override.
        let base_url = match &patch.base_url {
            Patch::Unset => current.base_url.trim().to_string(),
            Patch::Null => String::new(),
            Patch::Value(text) => text.trim().to_string(),
        };
        let rpm_limit = match &patch.rpm_limit {
            Patch::Unset => current.rpm_limit,
            Patch::Null => 0,
            Patch::Value(limit) => *limit,
        };
        check_endpoint(&protocol, &base_url, rpm_limit)?;
        self.ensure_endpoint_is_free(&protocol, &base_url, Some(provider_id))?;
        self.conn.execute(
            "UPDATE providers
             SET name = ?1, protocol = ?2, base_url = ?3,
                 api_key = COALESCE(?4, api_key), rpm_limit = ?5,
                 updated_at = ?6
             WHERE provider_id = ?7",
            params![
                patch.name.as_deref().unwrap_or(&current.name),
                protocol,
                base_url,
                // `null` on the key means "keep the stored one": the form never shows
                // it, so there is nothing to compare the field against. `COALESCE`
                // keeps the column's bytes without reading them into this process.
                patch.api_key.clone(),
                rpm_limit,
                stamp_now(),
                provider_id,
            ],
        )?;
        Ok(self
            .get_provider(provider_id)?
            .expect("the row was just updated"))
    }
    /// `DELETE /api/providers/{id}` — refused with a 409 while models point at it.
    pub fn delete_provider(&self, provider_id: &str) -> Result<(), LlmWriteError> {
        let used_by = self.provider_model_count(provider_id)?;
        if used_by > 0 {
            return Err(LlmWriteError::Conflict(format!(
                "Provider still has {used_by} model(s); move or delete them first."
            )));
        }
        let deleted = self.conn.execute(
            "DELETE FROM providers WHERE provider_id = ?1",
            [provider_id],
        )?;
        if deleted == 0 {
            return Err(LlmWriteError::NotFound("Provider not found.".to_string()));
        }
        Ok(())
    }
    /// `POST /api/models`.
    pub fn create_model(&self, input: ModelInput) -> Result<Model, LlmWriteError> {
        check_model_input(&input)?;
        self.require_provider(&input.provider_id)?;
        let model_id = uuid::Uuid::new_v4().to_string();
        let now = stamp_now();
        self.conn.execute(
            "INSERT INTO models (model_id, name, provider_id, supports_tool_calls,
                supports_image_input, thinking_mode, max_input_tokens, max_output_tokens,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![
                model_id,
                input.name,
                input.provider_id,
                i64::from(input.supports_tool_calls),
                i64::from(input.supports_image_input),
                i64::from(input.thinking_mode),
                input.max_input_tokens,
                input.max_output_tokens,
                now,
            ],
        )?;
        Ok(self
            .get_model(&model_id)?
            .expect("the row was just inserted"))
    }
    /// `PUT /api/models/{id}`.
    ///
    /// A named `provider_id` is checked **before** the row is looked up, so an
    /// unknown model with an unknown provider is a 400, not a 404 — the fixture has
    /// that pair.
    pub fn update_model(&self, model_id: &str, patch: ModelPatch) -> Result<Model, LlmWriteError> {
        check_model_patch(&patch)?;
        if let Some(provider_id) = &patch.provider_id {
            self.require_provider(provider_id)?;
        }
        let current = self
            .get_model(model_id)?
            .ok_or_else(|| LlmWriteError::NotFound("Model not found.".to_string()))?;
        self.conn.execute(
            "UPDATE models
             SET name = ?1, provider_id = ?2, supports_tool_calls = ?3,
                 supports_image_input = ?4, thinking_mode = ?5, max_input_tokens = ?6,
                 max_output_tokens = ?7, updated_at = ?8
             WHERE model_id = ?9",
            params![
                patch.name.as_deref().unwrap_or(&current.name),
                patch.provider_id.as_deref().unwrap_or(&current.provider_id),
                i64::from(
                    patch
                        .supports_tool_calls
                        .unwrap_or(current.supports_tool_calls)
                ),
                i64::from(
                    patch
                        .supports_image_input
                        .unwrap_or(current.supports_image_input)
                ),
                i64::from(patch.thinking_mode.unwrap_or(current.thinking_mode)),
                patch.max_input_tokens.unwrap_or(current.max_input_tokens),
                patch.max_output_tokens.unwrap_or(current.max_output_tokens),
                stamp_now(),
                model_id,
            ],
        )?;
        Ok(self.get_model(model_id)?.expect("the row was just updated"))
    }
    /// `DELETE /api/models/{id}`.
    pub fn delete_model(&self, model_id: &str) -> Result<(), LlmWriteError> {
        let deleted = self
            .conn
            .execute("DELETE FROM models WHERE model_id = ?1", [model_id])?;
        if deleted == 0 {
            return Err(LlmWriteError::NotFound("Model not found.".to_string()));
        }
        Ok(())
    }
}

impl Store {
    pub fn list_providers(&self) -> rusqlite::Result<Vec<Provider>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.provider_id, p.name, p.protocol, p.base_url, p.rpm_limit,
                    (SELECT COUNT(*) FROM models m WHERE m.provider_id = p.provider_id) AS model_count,
                    p.created_at, p.updated_at
             FROM providers p
             ORDER BY p.created_at ASC",
        )?;
        let rows = stmt.query_map([], provider_from_row)?;
        rows.collect()
    }

    pub fn list_models(&self) -> rusqlite::Result<Vec<Model>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.model_id, m.name, m.provider_id, p.name AS provider_name,
                    p.protocol AS protocol, p.base_url AS base_url,
                    m.supports_tool_calls, m.supports_image_input, m.thinking_mode,
                    m.max_input_tokens, m.max_output_tokens, m.created_at, m.updated_at
             FROM models m
             LEFT JOIN providers p ON p.provider_id = m.provider_id
             ORDER BY m.created_at ASC",
        )?;
        let rows = stmt.query_map([], model_from_row)?;
        rows.collect()
    }

    /// The name of one model, or `None` when the id names nothing.
    ///
    /// This is the whole of `llm.get_model(...)`'s "does it still exist" question as
    /// far as the config page is concerned: a stored translation id whose model was
    /// deleted resolves to "not configured", so the check only needs the row to exist.
    /// Nothing secret is read — `name` is the display string.
    pub fn model_name(&self, model_id: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT name FROM models WHERE model_id = ?",
                [model_id],
                |row| row.get(0),
            )
            .optional()
    }
}
