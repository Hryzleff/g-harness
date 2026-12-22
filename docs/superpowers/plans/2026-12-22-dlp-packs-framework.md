# Declarative DLP Packs Framework Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a multi-locale, enterprise-tunable declarative DLP framework (`DlpPack` v1 JSON) with built-in mathematical validators, curated regional/universal packs (`universal-financial`, `ru-152fz`, `eu-gdpr`, `us-pii`), 3-tier corporate discovery (`builtin` -> `<config_dir>/dlp/packs` -> `<project>/.g-harness/dlp-packs` + `ProjectBundle`), entity clustering in `SessionVault`, unified NER post-filtering, and configurable vault TTL retention.

**Architecture:** Split pure mathematical validators & script-aware entity clustering (`src-tauri/src/dlp_validators.rs`) from declarative JSON pack parsing, 3-tier discovery, and compiled runtime profiles (`src-tauri/src/dlp_packs.rs`). Every built-in and custom pack compiles into a cached `Arc<CompiledDlpProfile>` that drives one-way `mask_with`, `StreamingMasker`, reversible `SessionVault`, `smart_dlp` NER post-filtering, and `office_engine` through one unified path.

**Tech Stack:** Rust (`regex`, `chrono`, `rusqlite`, `serde`), Tauri 2 IPC, React 19, TypeScript, Vitest, Cargo test/clippy.

## Global Constraints

- **Clean-room MIT implementation:** Zero copied AGPL-3.0 code or sample datasets; only public standards (ISO 7812 Luhn, ISO 13616 IBAN mod-97, FNS INN/OGRN, PFR SNILS, US SSN, GB 11643 CN ID18).
- **Zero new dependencies:** Reuse existing `Cargo.toml` and `package.json` crates/packages.
- **Multi-locale safety:** Default `enabledPacks = ["universal-financial"]` (Luhn cards + IBAN + EN/international legal prefixes & stop-list) produces zero regional false positives on EN/DE/FR/ES/ZH/RU. Regional packs (`ru-152fz`, `eu-gdpr`, `us-pii`) are explicit opt-in globally, per project, or via team bundle.
- **Line-bounded & ReDoS-safe custom packs:** Custom regexes compile via Rust `regex::RegexBuilder` (linear-time O(n), 2 MB size cap) and are enforced line-bounded (`(?s)` / literal `\n` rejected; matches containing `\n` skipped) so custom packs can never hang or break `StreamingMasker`.
- **Worker DB safety:** Startup vault TTL purge and global pack sync run only in main app setup (`src-tauri/src/lib.rs`), never in `Db::open_worker`.
- **i18n & UI hygiene:** Exact 1:1 EN/RU parity in `src/lib/i18n/messages/`; zero Cyrillic outside `src/lib/i18n/messages/`, `src/lib/i18n/core.ts`, and `*.test.ts(x)`; `rem`-only typography.

## Review Focus

1. **Cross-locale false-positive isolation:** Under default `["universal-financial"]`, UK EAN-13 barcode `5012345678900`, Unix timestamps `1712345678`/`1700000000000`, and 10-digit order `8120400123` survive untouched; valid IBAN (`DE89370400440532013000`) and Luhn card (`4276 3800 1234 5679`) are masked → pinned in Tasks 1–3.
2. **Custom corporate pack safety & validation:** Malformed regex, multiline `(?s)` regex, invalid capture group, or unknown validator in imported JSON returns a clear error instead of panicking or breaking `StreamingMasker` → pinned in Task 2.
3. **Compound `ИНН/КПП` & 3-byte streaming:** With `ru-152fz` enabled, `ИНН/КПП 7707083893/773601001` masks both values preserving labels/slash; `"ИНН\n7707083893"` never binds across `\n`; 3-byte chunk streaming never leaks IBAN/card/INN/SNILS → pinned in Tasks 2 & 3.
4. **Clustering accuracy & NER noise filtering:** `Иван Петров` ≠ `Сергей Петров`; `Белоусова Аркадия Геннадьевича` + `Белоусов А.Г.` + `Аркадий Геннадьевич` share `{{PERSON_1}}` and upgrade canonical `original` via `Db::upsert_vault_entries`; `John Smith` + `J. Smith` share `{{PERSON_1}}`; `"ООО «Ромашка»"` + `"Ромашка"` share `{{ORG_1}}` without dangling `"ООО {{ORG_1}}"`; `"Поставщика"`/`"Заказчику"`/`"КС-3"`/`"Supplier"` dropped while `"ООО «Строй-2025»"` survives → pinned in Tasks 3 & 4.
5. **Active session TTL protection & PII-free audit logs:** Session updated 1 day ago keeps 15-day-old vault under 7-day TTL; idle 10-day-old session is purged; `audit_events.payload` never contains decrypted `original` → pinned in Task 5.

---

### Task 1: Mathematical Validators & Script-Aware Entity Clustering (`src-tauri/src/dlp_validators.rs`)

**Files:**
- Create: `src-tauri/src/dlp_validators.rs`
- Modify: `src-tauri/src/lib.rs` (`mod dlp_validators;`)

**Interfaces:**
- Produces:
  - `pub enum ValidatorKind { None, Luhn, CardBinLuhn, Iban, RuInn, RuSnils, RuOgrn, RuKppRegion, UsSsn, CnId18 }`
  - `pub enum PersonMatcherKind { Latin, CyrillicFio }`
  - `pub enum PhoneNormalizerKind { DigitsOnly, Ru8To7 }`
  - `pub struct ClusteringRules { pub digits_only_categories: HashSet<String>, pub org_legal_prefixes: Vec<String>, pub phone_normalizer: PhoneNormalizerKind, pub person_matchers: Vec<PersonMatcherKind> }`
  - `pub fn validate_candidate(kind: ValidatorKind, candidate: &str) -> bool`
  - `pub fn canonical_vault_key(category: &str, raw: &str, rules: &ClusteringRules) -> String`
  - `pub fn expand_org_legal_prefix(text: &str, start: usize, end: usize, prefixes: &[String]) -> (usize, usize)`
  - `pub struct PersonSignature` + `extract_person_signature` + `person_signatures_match` + `person_fullness` + `normalize_person_display`

- [ ] **Step 1:** Write failing unit tests for all validators (Luhn, CardBinLuhn, IBAN mod-97, RU INN/SNILS/OGRN/KPP, US SSN, CN ID18), ORG prefix expansion (RU/EN/EU), and Latin + Cyrillic person clustering.
- [ ] **Step 2:** Verify failure (`cargo test --manifest-path src-tauri/Cargo.toml dlp_validators::tests`).
- [ ] **Step 3:** Implement `src-tauri/src/dlp_validators.rs`.
- [ ] **Step 4:** Verify pass (`cargo test --manifest-path src-tauri/Cargo.toml dlp_validators::tests`).
- [ ] **Step 5:** Commit.

---

### Task 2: Declarative DLP Packs Engine, Built-in Packs & 3-Tier Discovery (`src-tauri/src/dlp_packs.rs`)

**Files:**
- Create: `src-tauri/src/dlp_packs.rs`
- Create: `src-tauri/src/dlp_packs/universal-financial.json`
- Create: `src-tauri/src/dlp_packs/ru-152fz.json`
- Create: `src-tauri/src/dlp_packs/eu-gdpr.json`
- Create: `src-tauri/src/dlp_packs/us-pii.json`
- Modify: `src-tauri/src/lib.rs` (`mod dlp_packs;`)

**Interfaces:**
- Consumes: `crate::dlp_validators::*`, `crate::masking::DetectedSpan`
- Produces:
  - `pub const DLP_PACK_SCHEMA_VERSION: u32 = 1;`
  - `pub const DEFAULT_ENABLED_PACKS: &[&str] = &["universal-financial"];`
  - `pub struct DlpPack`, `pub struct DlpRuleSpec`, `pub struct DlpTermSpec`, `pub struct DlpPackInfo`, `pub struct CompiledDlpProfile`, `pub struct RuleMatch`
  - `pub fn parse_and_validate_pack(raw_json: &str) -> Result<DlpPack, AppError>`
  - `pub fn sync_global_packs(config_dir: &Path)`
  - `pub fn list_packs(config_dir: &Path, project_folders: &[String], enabled_ids: &[String]) -> Vec<DlpPackInfo>`
  - `pub fn save_custom_pack(config_dir: &Path, project_folder: Option<&Path>, raw_json: &str) -> Result<DlpPackInfo, AppError>`
  - `pub fn delete_custom_pack(config_dir: &Path, project_folder: Option<&Path>, pack_id: &str) -> Result<(), AppError>`
  - `pub fn export_pack_json(config_dir: &Path, project_folders: &[String], pack_id: &str) -> Result<String, AppError>`
  - `pub fn compile_for_enabled_ids(enabled_ids: &[String]) -> Arc<CompiledDlpProfile>`
  - `pub fn compile_for_context(config_dir: &Path, enabled_ids: &[String], project_folders: &[String]) -> Arc<CompiledDlpProfile>`
  - `CompiledDlpProfile::find_rule_matches(&self, text: &str) -> Vec<RuleMatch>`
  - `CompiledDlpProfile::find_prose_entities(&self, text: &str) -> Vec<DetectedSpan>`
  - `CompiledDlpProfile::postprocess_ner_spans(&self, text: &str, ner_spans: Vec<DetectedSpan>) -> Vec<DetectedSpan>`

- [ ] **Step 1:** Write failing unit tests covering all 4 built-in packs, custom JSON pack import/validation/rejection (bad regex, multiline `(?s)`, out-of-bounds capture group), 3-tier discovery, cross-locale non-interference (`universal-financial` vs EAN-13/timestamps), and `ru-152fz` compound `ИНН/КПП` + line-break isolation.
- [ ] **Step 2:** Verify failure (`cargo test --manifest-path src-tauri/Cargo.toml dlp_packs::tests`).
- [ ] **Step 3:** Create the 4 built-in JSON packs and implement `src-tauri/src/dlp_packs.rs`.
- [ ] **Step 4:** Verify pass (`cargo test --manifest-path src-tauri/Cargo.toml dlp_packs::tests`).
- [ ] **Step 5:** Commit.

---

### Task 3: Integrate `CompiledDlpProfile` & Clustering Into `masking.rs`, `db.rs` & `bundles.rs`

**Files:**
- Modify: `src-tauri/src/masking.rs`
- Modify: `src-tauri/src/db.rs` (`upsert_vault_entries`)
- Modify: `src-tauri/src/bundles.rs` (`ProjectBundle.dlp_packs`)
- Modify: `src-tauri/src/pi_bridge.rs`, `src-tauri/src/bg_tasks.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/db_tests.rs` (update `MaskingPolicy` `Clone` / `enabled_packs`)

**Interfaces:**
- Produces:
  - `MaskingPolicy.enabled_packs: Vec<String>` (default `["universal-financial"]`)
  - `mask_with_profile(text, policy, profile)` / `mask_with_vault_profile(text, policy, vault, profile, ner)`
  - `SessionVault::with_clustering(session_id, entries, rules)` + `SessionVault::take_updated_entries(&mut self) -> Vec<VaultEntry>`
  - `Db::upsert_vault_entries(&self, entries: &[VaultEntry]) -> Result<(), AppError>`

- [ ] **Step 1:** Write failing tests in `masking.rs`, `db_tests.rs`, and `bundles.rs` for `enabledPacks` backward-compat JSON, 3-byte streaming of IBAN/cards/INN/SNILS, person/org/phone/requisite clustering & fullness upgrade persistence, and bundle pack round-trip.
- [ ] **Step 2:** Verify failure.
- [ ] **Step 3:** Implement integration in `masking.rs`, `db.rs`, `bundles.rs`, and call sites.
- [ ] **Step 4:** Verify pass (`cargo test --manifest-path src-tauri/Cargo.toml --lib`).
- [ ] **Step 5:** Commit.

---

### Task 4: Unified NER Post-Processor & Live Profile Tester (`smart_dlp.rs`, `commands.rs`, `office_engine.rs`)

**Files:**
- Modify: `src-tauri/src/smart_dlp.rs`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/office_engine.rs`

- [ ] **Step 1:** Write failing tests verifying `postprocess_ner_spans` filters EN + RU contract roles/agencies/digit-codes while preserving `"ООО «Строй-2025»"` / `"Acme 2025 LLC"` and `"ИП Соколов А.В."` (person part only), and verifying `test_dlp_profile` works both with and without an installed ONNX model.
- [ ] **Step 2:** Verify failure.
- [ ] **Step 3:** Wire `CompiledDlpProfile` into `commands.rs` masking worker, `office_engine.rs`, and `smart_dlp::test_model` / `test_dlp_profile`.
- [ ] **Step 4:** Verify pass (`cargo test --manifest-path src-tauri/Cargo.toml --lib`).
- [ ] **Step 5:** Commit.

---

### Task 5: Universal Vault TTL Retention, Startup Purge & Pack Management IPC (`db.rs`, `commands.rs`, `lib.rs`)

**Files:**
- Modify: `src-tauri/src/db.rs`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Test: `src-tauri/src/db_tests.rs`

- [ ] **Step 1:** Write failing tests in `db_tests.rs` for `get_vault_ttl_days` (default 7), `set_vault_ttl_days` (0..=365 validation), `purge_expired_vault_entries` (keeps active sessions, purges idle sessions, PII-free `vault_purged` audit), and `clear_session_vault`.
- [ ] **Step 2:** Verify failure.
- [ ] **Step 3:** Implement DB methods, startup sync/purge in `lib.rs` (main app only, never `open_worker`), and Tauri IPC commands (`list_dlp_packs`, `import_dlp_pack`, `delete_dlp_pack`, `export_dlp_pack`, `test_dlp_profile`, `get_vault_ttl_days`, `set_vault_ttl_days`, `purge_expired_vaults`, `clear_session_vault`).
- [ ] **Step 4:** Verify pass (`cargo test --manifest-path src-tauri/Cargo.toml --lib`).
- [ ] **Step 5:** Commit.

---

### Task 6: Frontend DLP Packs Manager, Live Tester, Vault Retention UI & EN/RU i18n

**Files:**
- Modify: `src/lib/types.ts`
- Modify: `src/lib/api.ts`
- Modify: `src/lib/store.ts`
- Modify: `src/lib/store.test.ts`
- Modify: `src/components/panels/settings/masking-section.tsx`
- Modify: `src/components/project/project-settings-view.tsx`
- Modify: `src/components/chat/dlp-vault-pill.tsx`
- Modify: `src/lib/i18n/messages/panels.ts`
- Modify: `src/lib/i18n/messages/chat.ts`

- [ ] **Step 1:** Write failing Vitest tests in `src/lib/store.test.ts` for `defaultMaskingPolicy.enabledPacks` (`["universal-financial"]`) and `clearSessionVault`.
- [ ] **Step 2:** Verify failure (`npm.cmd test`).
- [ ] **Step 3:** Implement types, API bindings, store action, Settings DLP Packs card (enable/disable built-in & custom packs, import JSON file, export JSON template, delete custom pack, live DLP profile tester), Vault Retention row (TTL selector + Purge expired), Project Settings pack toggles, `DlpVaultPill` clear button, and 1:1 EN/RU i18n.
- [ ] **Step 4:** Verify pass (`npm.cmd run check`, `npm.cmd test`, `npm.cmd run build`).
- [ ] **Step 5:** Commit.

---

### Task 7: Full Verification Gates, Live E2E, Final Self-Review & Push

- [ ] Run full `g-harness-dev` gate suite (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`, `npm.cmd run verify:harness`, `npm.cmd run check`, `npm.cmd test`, `npm.cmd run build`, release build, `npm.cmd run verify:gui`).
- [ ] Self-review diff against all 5 Review Focus items.
- [ ] Push `origin main` and check `gh run list --repo Hryzleff/g-harness -L 3`.
