use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, YafaError};
use crate::ingest::KnownFonts;
use crate::model::{
    AxisInfo, FontFormat, FontStyle, LicenseKind, ParsedFontMetadata, normalize_tag,
};

/// Up to 3, cached catalogs were classified differently and must be fetched again.
/// 5 added [`CHANGE_TRACKING_TABLES`].
/// 6 aligned `families_fts.rowid` with `local_families.rowid`, indexed `catalog_entries(provider, slug)`,
/// and tracked indexed custom tags in `family_custom_tags`.
/// 7 added the scripts of fonts.
/// 8 added the notes from `family.toml`.
/// 9 has no new columns, but more fonts in the catalogs, which must be fetched again.
/// 10 added [`FONT_UPDATES_TABLE`] and versions in the catalogs.
/// 11 added `source_font` to the families.
const SCHEMA_VERSION: i32 = 11;

/// Installed fonts that had a newer version when their sources were asked last.
const FONT_UPDATES_TABLE: &str = "
    DROP TABLE IF EXISTS font_updates;
    CREATE TABLE font_updates (
        slug TEXT PRIMARY KEY,
        source TEXT NOT NULL,
        installed_version TEXT,
        latest_version TEXT NOT NULL
    );
";

/// Remember which files were read last, so unchanged ones are not read again.
/// An older yafa version leaves these tables behind when it resets a newer database.
const CHANGE_TRACKING_TABLES: &str = "
    DROP TABLE IF EXISTS family_manifests;
    DROP TABLE IF EXISTS family_custom_tags;
    DROP TABLE IF EXISTS system_font_files;

    CREATE TABLE family_manifests (
        slug TEXT PRIMARY KEY REFERENCES local_families(slug) ON DELETE CASCADE,
        size INTEGER NOT NULL,
        mtime_secs INTEGER NOT NULL,
        mtime_nanos INTEGER NOT NULL
    );

    CREATE TABLE family_custom_tags (
        slug TEXT PRIMARY KEY REFERENCES local_families(slug) ON DELETE CASCADE,
        tags_json TEXT NOT NULL
    );

    CREATE TABLE system_font_files (
        path TEXT PRIMARY KEY,
        size INTEGER NOT NULL,
        mtime_secs INTEGER NOT NULL,
        mtime_nanos INTEGER NOT NULL,
        faces_json TEXT NOT NULL
    );
";

/// Size and modification time of a file. Equal stamps mean the file has not changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
}

impl FileStamp {
    pub fn of(meta: &fs::Metadata) -> Self {
        let (mtime_secs, mtime_nanos) = match meta.modified() {
            Ok(time) => match time.duration_since(UNIX_EPOCH) {
                Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
                Err(e) => {
                    let d = e.duration();
                    (-(d.as_secs() as i64), d.subsec_nanos())
                }
            },
            Err(_) => (0, 0),
        };
        Self {
            size: meta.len(),
            mtime_secs,
            mtime_nanos,
        }
    }

    /// Reads the columns `size, mtime_secs, mtime_nanos` starting at `first`.
    fn from_row(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            size: row.get::<_, i64>(first)? as u64,
            mtime_secs: row.get(first + 1)?,
            mtime_nanos: row.get::<_, i64>(first + 2)? as u32,
        })
    }
}

/// A font file of the operating system with the faces found in it. No faces means the file
/// could not be read as a font.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemFontFile {
    pub stamp: FileStamp,
    pub faces: Vec<ParsedFontMetadata>,
}

/// Fast change-detection fingerprint stored in `local_files`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFingerprint {
    pub stamp: FileStamp,
    pub sha256: String,
}

/// A newer version of an installed font. It only counts while the font still comes from `source`
/// in `installed_version`, as it can be updated on another computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontUpdate {
    pub slug: String,
    pub source: String,
    pub installed_version: Option<String>,
    pub latest_version: String,
}

/// Persisted record for a family in `local_families`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FamilyRecord {
    pub slug: String,
    pub name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub source: Option<String>,
    /// See [`crate::FamilyManifest::source_font`].
    pub source_font: Option<String>,
    pub source_url: Option<String>,
    pub license: LicenseKind,
    pub license_text_file: Option<String>,
    pub notes: Option<String>,
    pub is_variable: bool,
    pub style_count: usize,
    pub tags: BTreeSet<String>,
    pub axes: Vec<AxisInfo>,
    /// See [`ParsedFontMetadata::scripts`].
    pub scripts: BTreeSet<String>,
}

/// Persisted record for a single font file in `local_files`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexedFontFile {
    pub rel_path: String,
    pub family_slug: String,
    pub filename: String,
    pub size: u64,
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub sha256: String,
    pub format: FontFormat,
    pub subfamily: String,
    pub full_name: Option<String>,
    pub postscript_name: Option<String>,
    pub weight: u16,
    pub width: f32,
    pub style: FontStyle,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    /// See [`ParsedFontMetadata::scripts`].
    pub scripts: BTreeSet<String>,
}

/// Lightweight family summary returned by list and search queries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FamilySummary {
    pub slug: String,
    pub name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub source: Option<String>,
    /// See [`crate::FamilyManifest::source_font`].
    pub source_font: Option<String>,
    pub source_url: Option<String>,
    pub license: LicenseKind,
    pub license_text_file: Option<String>,
    pub notes: Option<String>,
    pub is_variable: bool,
    pub style_count: usize,
    pub tags: BTreeSet<String>,
    pub axes: Vec<AxisInfo>,
    /// See [`ParsedFontMetadata::scripts`].
    pub scripts: BTreeSet<String>,
    pub updated_at: i64,
}

/// Full local family details including all indexed font files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FamilyDetail {
    pub family: FamilySummary,
    pub files: Vec<IndexedFontFile>,
}

/// Filter parameters for searching local families via SQLite FTS5.
#[derive(Debug, Default, Clone)]
pub struct SearchQuery {
    pub text: Option<String>,
    pub tags: Vec<String>,
    pub variable_only: bool,
    pub commercial_safe_only: bool,
    pub slugs: Option<BTreeSet<String>>,
}

/// Persisted HTTP sync state for an online catalog provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSyncState {
    pub provider: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_synced_at: i64,
}

/// Cached online catalog entry stored in `catalog_entries`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogCacheRow {
    pub id: String,
    pub slug: String,
    pub provider: String,
    pub name: String,
    pub designer: Option<String>,
    pub license: LicenseKind,
    pub is_variable: bool,
    pub tags: BTreeSet<String>,
    pub metadata_json: String,
    pub fetched_at: i64,
}

/// Disposable SQLite + FTS5 cache index (`cache.db`).
pub struct CacheDb {
    conn: Connection,
}

impl CacheDb {
    /// Opens or creates `cache.db` at `path`, rebuilding tables if schema version mismatches.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| YafaError::io(parent, e))?;
        }
        let conn = Connection::open(path)?;
        // NORMAL never corrupts a WAL database; at worst the last writes are lost in a power
        // failure, and everything in here can be rebuilt.
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;",
        )?;
        let mut db = Self { conn };
        db.ensure_schema()?;
        Ok(db)
    }

    /// Opens an in-memory SQLite database initialized with the current schema.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let mut db = Self { conn };
        db.ensure_schema()?;
        Ok(db)
    }

    fn ensure_schema(&mut self) -> Result<()> {
        let version_of = |conn: &Connection| -> rusqlite::Result<i32> {
            conn.query_row("PRAGMA user_version;", [], |row| row.get(0))
        };
        if version_of(&self.conn)? == SCHEMA_VERSION {
            return Ok(());
        }

        // Several tasks open the database at startup, but only one may upgrade it.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = version_of(&tx)?;
        if version == SCHEMA_VERSION {
            return Ok(());
        }

        if matches!(version, 7..=10) {
            if version == 7 {
                // Without its stamp, a `family.toml` is read again. It may already have notes.
                tx.execute_batch(
                    "ALTER TABLE local_families ADD COLUMN notes TEXT;
                     DELETE FROM family_manifests;",
                )?;
            }
            if version < 10 {
                tx.execute_batch("DELETE FROM provider_sync_state;")?;
                tx.execute_batch(FONT_UPDATES_TABLE)?;
            }
            tx.execute_batch("ALTER TABLE local_families ADD COLUMN source_font TEXT;")?;
            tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            tx.commit()?;
            return Ok(());
        }

        if matches!(version, 2..=6) {
            // Keep the local index: it is how a missing library folder is recognized.
            if version < 4 {
                tx.execute_batch("DELETE FROM catalog_entries;")?;
            }
            // The font lists are loaded again for their scripts. Until then, the old ones are
            // shown. Local files get their scripts from `set_file_scripts`.
            tx.execute_batch(
                "DELETE FROM provider_sync_state;
                 ALTER TABLE local_families ADD COLUMN scripts_json TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE local_families ADD COLUMN notes TEXT;
                 ALTER TABLE local_families ADD COLUMN source_font TEXT;
                 ALTER TABLE local_files ADD COLUMN scripts_json TEXT;",
            )?;
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_catalog_entries_provider_slug
                 ON catalog_entries(provider, slug);",
            )?;
            tx.execute_batch(CHANGE_TRACKING_TABLES)?;
            tx.execute_batch(FONT_UPDATES_TABLE)?;
            if version < 6 {
                // Re-align families_fts.rowid with local_families.rowid for O(log N) deletes.
                tx.execute_batch("DELETE FROM families_fts;")?;
                let mut rows_to_index = Vec::new();
                {
                    let mut stmt = tx.prepare(
                        "SELECT f.rowid, f.slug, f.name, COALESCE(f.designer, ''), f.tags_json,
                                COALESCE((SELECT GROUP_CONCAT(lf.subfamily, ' ')
                                          FROM local_files lf WHERE lf.family_slug = f.slug), '')
                         FROM local_families f",
                    )?;
                    let rows = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                        ))
                    })?;
                    for row in rows {
                        rows_to_index.push(row?);
                    }
                }
                let mut insert = tx.prepare(
                    "INSERT INTO families_fts (rowid, slug, name, designer, tags, subfamilies)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?;
                for (rowid, slug, name, designer, tags_json, subfamilies) in rows_to_index {
                    let tags: BTreeSet<String> =
                        serde_json::from_str(&tags_json).unwrap_or_default();
                    let tags_text = tags.into_iter().collect::<Vec<_>>().join(" ");
                    insert.execute(params![rowid, slug, name, designer, tags_text, subfamilies])?;
                }
            }
            tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            tx.commit()?;
            return Ok(());
        }

        tx.execute_batch(
            "
            DROP TABLE IF EXISTS family_manifests;
            DROP TABLE IF EXISTS family_custom_tags;
            DROP TABLE IF EXISTS families_fts;
            DROP TABLE IF EXISTS local_files;
            DROP TABLE IF EXISTS local_families;
            DROP TABLE IF EXISTS catalog_entries;
            DROP TABLE IF EXISTS provider_sync_state;
            DROP TABLE IF EXISTS pending_cleanup;

            CREATE TABLE local_families (
                slug TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                designer TEXT,
                foundry TEXT,
                source TEXT,
                source_font TEXT,
                source_url TEXT,
                license TEXT NOT NULL,
                license_text_file TEXT,
                notes TEXT,
                is_variable INTEGER NOT NULL DEFAULT 0,
                style_count INTEGER NOT NULL DEFAULT 0,
                tags_json TEXT NOT NULL DEFAULT '[]',
                axes_json TEXT NOT NULL DEFAULT '[]',
                scripts_json TEXT NOT NULL DEFAULT '[]',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE local_files (
                rel_path TEXT PRIMARY KEY,
                family_slug TEXT NOT NULL REFERENCES local_families(slug) ON DELETE CASCADE,
                filename TEXT NOT NULL,
                size INTEGER NOT NULL,
                mtime_secs INTEGER NOT NULL,
                mtime_nanos INTEGER NOT NULL,
                sha256 TEXT NOT NULL,
                format TEXT NOT NULL,
                subfamily TEXT NOT NULL,
                full_name TEXT,
                postscript_name TEXT,
                weight INTEGER NOT NULL,
                width REAL NOT NULL,
                style TEXT NOT NULL,
                is_variable INTEGER NOT NULL DEFAULT 0,
                axes_json TEXT NOT NULL DEFAULT '[]',
                scripts_json TEXT
            );

            CREATE INDEX idx_local_files_family_slug ON local_files(family_slug);
            CREATE INDEX idx_local_files_sha256 ON local_files(sha256);

            CREATE TABLE catalog_entries (
                id TEXT PRIMARY KEY,
                slug TEXT NOT NULL,
                provider TEXT NOT NULL,
                name TEXT NOT NULL,
                designer TEXT,
                license TEXT NOT NULL,
                is_variable INTEGER NOT NULL DEFAULT 0,
                tags_json TEXT NOT NULL DEFAULT '[]',
                metadata_json TEXT NOT NULL DEFAULT '{}',
                fetched_at INTEGER NOT NULL
            );

            CREATE INDEX idx_catalog_entries_provider_slug ON catalog_entries(provider, slug);

            CREATE TABLE provider_sync_state (
                provider TEXT PRIMARY KEY,
                etag TEXT,
                last_modified TEXT,
                last_synced_at INTEGER NOT NULL
            );

            CREATE TABLE pending_cleanup (
                path TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL
            );

            CREATE VIRTUAL TABLE families_fts USING fts5(
                slug UNINDEXED,
                name,
                designer,
                tags,
                subfamilies,
                tokenize = 'unicode61 remove_diacritics 2'
            );
            ",
        )?;
        tx.execute_batch(CHANGE_TRACKING_TABLES)?;
        tx.execute_batch(FONT_UPDATES_TABLE)?;
        tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
        tx.commit()?;

        Ok(())
    }

    /// Runs `work` in one transaction: much faster for many writes, and all or nothing.
    pub fn batch<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = work(self);
        let finished = match result {
            Ok(value) => self
                .conn
                .execute_batch("COMMIT")
                .map(|()| value)
                .map_err(Into::into),
            Err(err) => Err(err),
        };
        if finished.is_err() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        finished
    }

    /// Stamps of the `family.toml` files the index was built from, by family.
    pub fn manifest_stamps(&self) -> Result<HashMap<String, FileStamp>> {
        let mut stmt = self
            .conn
            .prepare("SELECT slug, size, mtime_secs, mtime_nanos FROM family_manifests")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, FileStamp::from_row(row, 1)?)))?;
        rows.map(|row| row.map_err(Into::into)).collect()
    }

    pub fn set_manifest_stamp(&mut self, slug: &str, stamp: FileStamp) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR REPLACE INTO family_manifests (slug, size, mtime_secs, mtime_nanos)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        stmt.execute(params![
            slug,
            stamp.size as i64,
            stamp.mtime_secs,
            i64::from(stamp.mtime_nanos)
        ])?;
        Ok(())
    }

    /// Last-indexed custom tags per family slug, used to detect additions, edits, and removals.
    pub fn indexed_custom_tags(&self) -> Result<HashMap<String, BTreeSet<String>>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT slug, tags_json FROM family_custom_tags")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (slug, tags_json) = row?;
            let tags: BTreeSet<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            map.insert(slug, tags);
        }
        Ok(map)
    }

    pub fn set_indexed_custom_tags(
        &mut self,
        slug: &str,
        tags: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        match tags {
            Some(tags) if !tags.is_empty() => {
                let tags_json = serde_json::to_string(tags)?;
                let mut stmt = self.conn.prepare_cached(
                    "INSERT OR REPLACE INTO family_custom_tags (slug, tags_json)
                     VALUES (?1, ?2)",
                )?;
                stmt.execute(params![slug, tags_json])?;
            }
            _ => {
                let mut stmt = self
                    .conn
                    .prepare_cached("DELETE FROM family_custom_tags WHERE slug = ?1")?;
                stmt.execute([slug])?;
            }
        }
        Ok(())
    }

    /// Fast existence check for a family row without deserializing files or JSON.
    pub fn family_exists(&self, slug: &str) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT 1 FROM local_families WHERE slug = ?1 LIMIT 1")?;
        Ok(stmt.query_row([slug], |_| Ok(())).optional()?.is_some())
    }

    /// Everything known about the font files of the operating system, by path.
    pub fn system_font_files(&self) -> Result<HashMap<String, SystemFontFile>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, size, mtime_secs, mtime_nanos, faces_json FROM system_font_files",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                FileStamp::from_row(row, 1)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut files = HashMap::new();
        for row in rows {
            let (path, stamp, faces_json) = row?;
            // An entry that can't be read is simply scanned again.
            if let Ok(faces) = serde_json::from_str(&faces_json) {
                files.insert(path, SystemFontFile { stamp, faces });
            }
        }
        Ok(files)
    }

    pub fn update_system_font_files(
        &mut self,
        changed: &[(String, SystemFontFile)],
        removed: &[String],
    ) -> Result<()> {
        if changed.is_empty() && removed.is_empty() {
            return Ok(());
        }
        self.batch(|db| {
            let mut insert = db.conn.prepare(
                "INSERT OR REPLACE INTO system_font_files
                    (path, size, mtime_secs, mtime_nanos, faces_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (path, file) in changed {
                insert.execute(params![
                    path,
                    file.stamp.size as i64,
                    file.stamp.mtime_secs,
                    i64::from(file.stamp.mtime_nanos),
                    serde_json::to_string(&file.faces)?,
                ])?;
            }
            let mut delete = db
                .conn
                .prepare("DELETE FROM system_font_files WHERE path = ?1")?;
            for path in removed {
                delete.execute([path])?;
            }
            Ok(())
        })
    }

    /// Loads `(size, mtime_secs, mtime_nanos, sha256)` for all indexed local files.
    pub fn get_file_fingerprints(&self) -> Result<HashMap<String, FileFingerprint>> {
        let mut stmt = self
            .conn
            .prepare("SELECT rel_path, size, mtime_secs, mtime_nanos, sha256 FROM local_files")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                FileFingerprint {
                    stamp: FileStamp::from_row(row, 1)?,
                    sha256: row.get(4)?,
                },
            ))
        })?;

        let mut map = HashMap::new();
        for row in rows {
            let (rel_path, fp) = row?;
            map.insert(rel_path, fp);
        }
        Ok(map)
    }

    /// Returns the digest of every indexed font with the library paths it was indexed at.
    /// The index may be stale, so callers must check the files before relying on them.
    pub fn known_font_paths(&self, library: &Path) -> Result<KnownFonts> {
        let mut stmt = self
            .conn
            .prepare("SELECT sha256, rel_path FROM local_files")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut known = KnownFonts::new();
        for row in rows {
            let (sha256, rel_path) = row?;
            known
                .entry(sha256)
                .or_default()
                .push(library.join(rel_path));
        }
        Ok(known)
    }

    /// Looks up the first indexed file matching a given SHA-256 digest.
    pub fn find_file_by_sha256(&self, sha256: &str) -> Result<Option<IndexedFontFile>> {
        let mut stmt = self.conn.prepare(
            "SELECT rel_path, family_slug, filename, size, mtime_secs, mtime_nanos, sha256,
                    format, subfamily, full_name, postscript_name, weight, width, style,
                    is_variable, axes_json, scripts_json
             FROM local_files WHERE sha256 = ?1 LIMIT 1",
        )?;
        stmt.query_row([sha256], row_to_indexed_file)
            .optional()
            .map_err(Into::into)
    }

    /// Inserts or updates a family record and refreshes its FTS5 index row.
    /// `updated_at` stays as it is; see [`Self::mark_family_updated`].
    pub fn upsert_family(&mut self, family: &FamilyRecord, subfamilies_text: &str) -> Result<()> {
        let tags_json = serde_json::to_string(&family.tags)?;
        let axes_json = serde_json::to_string(&family.axes)?;
        let scripts_json = serde_json::to_string(&family.scripts)?;
        let tags_text = family.tags.iter().cloned().collect::<Vec<_>>().join(" ");
        let now = unix_now_secs();

        let tx = self.conn.savepoint()?;
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO local_families (
                    slug, name, designer, foundry, source, source_url, license, license_text_file,
                    is_variable, style_count, tags_json, axes_json, updated_at, scripts_json,
                    notes, source_font
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(slug) DO UPDATE SET
                    name = excluded.name,
                    designer = excluded.designer,
                    foundry = excluded.foundry,
                    source = excluded.source,
                    source_font = excluded.source_font,
                    source_url = excluded.source_url,
                    license = excluded.license,
                    license_text_file = excluded.license_text_file,
                    notes = excluded.notes,
                    is_variable = excluded.is_variable,
                    style_count = excluded.style_count,
                    tags_json = excluded.tags_json,
                    axes_json = excluded.axes_json,
                    scripts_json = excluded.scripts_json",
            )?;
            upsert.execute(params![
                family.slug,
                family.name,
                family.designer,
                family.foundry,
                family.source,
                family.source_url,
                family.license.as_str(),
                family.license_text_file,
                i32::from(family.is_variable),
                family.style_count as i64,
                tags_json,
                axes_json,
                now,
                scripts_json,
                family.notes,
                family.source_font,
            ])?;

            let mut rowid_stmt =
                tx.prepare_cached("SELECT rowid FROM local_families WHERE slug = ?1")?;
            let rowid: i64 = rowid_stmt.query_row([&family.slug], |row| row.get(0))?;

            let mut del_fts = tx.prepare_cached("DELETE FROM families_fts WHERE rowid = ?1")?;
            del_fts.execute([rowid])?;

            let mut ins_fts = tx.prepare_cached(
                "INSERT INTO families_fts (rowid, slug, name, designer, tags, subfamilies)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            ins_fts.execute(params![
                rowid,
                family.slug,
                family.name,
                family.designer.as_deref().unwrap_or(""),
                tags_text,
                subfamilies_text,
            ])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Notes that fonts of this family were added or replaced, for sorting by date.
    pub fn mark_family_updated(&mut self, slug: &str) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("UPDATE local_families SET updated_at = ?2 WHERE slug = ?1")?;
        stmt.execute(params![slug, unix_now_secs()])?;
        Ok(())
    }

    /// Inserts or updates a single font file record in `local_files`.
    pub fn upsert_file(&mut self, file: &IndexedFontFile) -> Result<()> {
        let axes_json = serde_json::to_string(&file.axes)?;
        let scripts_json = serde_json::to_string(&file.scripts)?;
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO local_files (
                rel_path, family_slug, filename, size, mtime_secs, mtime_nanos, sha256,
                format, subfamily, full_name, postscript_name, weight, width, style,
                is_variable, axes_json, scripts_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(rel_path) DO UPDATE SET
                family_slug = excluded.family_slug,
                filename = excluded.filename,
                size = excluded.size,
                mtime_secs = excluded.mtime_secs,
                mtime_nanos = excluded.mtime_nanos,
                sha256 = excluded.sha256,
                format = excluded.format,
                subfamily = excluded.subfamily,
                full_name = excluded.full_name,
                postscript_name = excluded.postscript_name,
                weight = excluded.weight,
                width = excluded.width,
                style = excluded.style,
                is_variable = excluded.is_variable,
                axes_json = excluded.axes_json,
                scripts_json = excluded.scripts_json",
        )?;
        stmt.execute(params![
            file.rel_path,
            file.family_slug,
            file.filename,
            file.size as i64,
            file.mtime_secs,
            file.mtime_nanos as i64,
            file.sha256,
            file.format.as_str(),
            file.subfamily,
            file.full_name,
            file.postscript_name,
            file.weight as i64,
            file.width as f64,
            file.style.as_str(),
            i32::from(file.is_variable),
            axes_json,
            scripts_json,
        ])?;
        Ok(())
    }

    /// Files indexed by an older version, which did not look for scripts.
    pub fn files_without_scripts(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT rel_path FROM local_files WHERE scripts_json IS NULL")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_file_scripts(&mut self, rel_path: &str, scripts: &BTreeSet<String>) -> Result<()> {
        self.conn
            .prepare_cached("UPDATE local_files SET scripts_json = ?2 WHERE rel_path = ?1")?
            .execute(params![rel_path, serde_json::to_string(scripts)?])?;
        Ok(())
    }

    /// Deletes indexed file rows matching `rel_paths`.
    pub fn delete_files(&mut self, rel_paths: &[String]) -> Result<usize> {
        if rel_paths.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.savepoint()?;
        let mut deleted = 0;
        {
            let mut stmt = tx.prepare("DELETE FROM local_files WHERE rel_path = ?1")?;
            for rel_path in rel_paths {
                deleted += stmt.execute([rel_path])?;
            }
        }
        tx.commit()?;
        Ok(deleted)
    }

    /// Deletes families that have zero remaining files from both `local_families` and `families_fts`.
    pub fn prune_empty_families(&mut self) -> Result<Vec<String>> {
        let empty: Vec<(i64, String)> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT f.rowid, f.slug FROM local_families f
                 LEFT JOIN local_files lf ON lf.family_slug = f.slug
                 GROUP BY f.slug
                 HAVING COUNT(lf.rel_path) = 0",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        if empty.is_empty() {
            return Ok(Vec::new());
        }

        let tx = self.conn.savepoint()?;
        {
            let mut del_fam = tx.prepare_cached("DELETE FROM local_families WHERE rowid = ?1")?;
            let mut del_fts = tx.prepare_cached("DELETE FROM families_fts WHERE rowid = ?1")?;
            for (rowid, _) in &empty {
                del_fts.execute([rowid])?;
                del_fam.execute([rowid])?;
            }
        }
        tx.commit()?;
        Ok(empty.into_iter().map(|(_, slug)| slug).collect())
    }

    /// Lists all indexed files belonging to `family_slug`.
    pub fn list_family_files(&self, family_slug: &str) -> Result<Vec<IndexedFontFile>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT rel_path, family_slug, filename, size, mtime_secs, mtime_nanos, sha256,
                    format, subfamily, full_name, postscript_name, weight, width, style,
                    is_variable, axes_json, scripts_json
             FROM local_files
             WHERE family_slug = ?1
             ORDER BY weight ASC, style ASC, filename ASC",
        )?;
        let rows = stmt.query_map([family_slug], row_to_indexed_file)?;
        let mut files = Vec::new();
        for row in rows {
            files.push(row?);
        }
        Ok(files)
    }

    /// Batch-lists all indexed files for a set of family slugs in minimal SQL queries.
    pub fn list_files_for_families(
        &self,
        slugs: &[&str],
    ) -> Result<HashMap<String, Vec<IndexedFontFile>>> {
        let mut out: HashMap<String, Vec<IndexedFontFile>> = HashMap::new();
        if slugs.is_empty() {
            return Ok(out);
        }
        // Chunk within SQLite's bind parameter limit (999).
        for chunk in slugs.chunks(500) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT rel_path, family_slug, filename, size, mtime_secs, mtime_nanos, sha256,
                        format, subfamily, full_name, postscript_name, weight, width, style,
                        is_variable, axes_json, scripts_json
                 FROM local_files
                 WHERE family_slug IN ({placeholders})
                 ORDER BY weight ASC, style ASC, filename ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(
                rusqlite::params_from_iter(chunk.iter()),
                row_to_indexed_file,
            )?;
            for row in rows {
                let file = row?;
                out.entry(file.family_slug.clone()).or_default().push(file);
            }
        }
        Ok(out)
    }

    /// Returns a family and all of its indexed font files, if present.
    pub fn get_family_detail(&self, slug: &str) -> Result<Option<FamilyDetail>> {
        let summary = self
            .conn
            .query_row(
                "SELECT slug, name, designer, foundry, source, source_url, license, license_text_file,
                        is_variable, style_count, tags_json, axes_json, updated_at, scripts_json,
                        notes, source_font
                 FROM local_families WHERE slug = ?1",
                [slug],
                row_to_family_summary,
            )
            .optional()?;

        let Some(family) = summary else {
            return Ok(None);
        };
        let files = self.list_family_files(slug)?;
        Ok(Some(FamilyDetail { family, files }))
    }

    /// Lists all local families sorted alphabetically by display name.
    pub fn list_all_families(&self) -> Result<Vec<FamilySummary>> {
        self.search_local_families(&SearchQuery::default())
    }

    /// Searches local families using SQLite FTS5 with safe prefix tokenization and filters.
    pub fn search_local_families(&self, query: &SearchQuery) -> Result<Vec<FamilySummary>> {
        let fts_match = query.text.as_deref().and_then(sanitize_fts_query);

        let raw_results: Vec<FamilySummary> = if let Some(match_expr) = fts_match {
            let mut stmt = self.conn.prepare(
                "SELECT f.slug, f.name, f.designer, f.foundry, f.source, f.source_url, f.license,
                        f.license_text_file, f.is_variable, f.style_count, f.tags_json, f.axes_json,
                        f.updated_at, f.scripts_json, f.notes, f.source_font
                 FROM families_fts
                 JOIN local_families f ON f.slug = families_fts.slug
                 WHERE families_fts MATCH ?1
                 ORDER BY bm25(families_fts), f.name COLLATE NOCASE ASC",
            )?;
            let rows = stmt.query_map([match_expr], row_to_family_summary)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        } else if query.text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            // Query contained only punctuation/operators that yield zero searchable tokens.
            return Ok(Vec::new());
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT slug, name, designer, foundry, source, source_url, license,
                        license_text_file, is_variable, style_count, tags_json, axes_json, updated_at,
                        scripts_json, notes, source_font
                 FROM local_families
                 ORDER BY name COLLATE NOCASE ASC",
            )?;
            let rows = stmt.query_map([], row_to_family_summary)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };

        let required_tags: Vec<String> = query
            .tags
            .iter()
            .map(|t| normalize_tag(t))
            .filter(|t| !t.is_empty())
            .collect();

        let filtered = raw_results
            .into_iter()
            .filter(|family| {
                if query.variable_only && !family.is_variable {
                    return false;
                }
                if query.commercial_safe_only && !family.license.is_commercial_safe() {
                    return false;
                }
                if let Some(allowed) = &query.slugs
                    && !allowed.contains(&family.slug)
                {
                    return false;
                }
                required_tags.is_empty()
                    || required_tags.iter().all(|tag| family.tags.contains(tag))
            })
            .collect();

        Ok(filtered)
    }

    /// Records a path (e.g. a locked Windows font copy) to be deleted on next startup.
    pub fn add_pending_cleanup(&self, path: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO pending_cleanup (path, created_at) VALUES (?1, ?2)",
            params![path, unix_now_secs()],
        )?;
        Ok(())
    }

    /// Lists all paths queued in `pending_cleanup`.
    pub fn list_pending_cleanup(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM pending_cleanup ORDER BY created_at ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Removes a path from `pending_cleanup`.
    pub fn remove_pending_cleanup(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pending_cleanup WHERE path = ?1", [path])?;
        Ok(())
    }

    /// Loads stored ETag / Last-Modified / timestamp state for `provider`.
    pub fn get_provider_sync_state(&self, provider: &str) -> Result<Option<ProviderSyncState>> {
        self.conn
            .query_row(
                "SELECT provider, etag, last_modified, last_synced_at
                 FROM provider_sync_state WHERE provider = ?1",
                [provider],
                |row| {
                    Ok(ProviderSyncState {
                        provider: row.get(0)?,
                        etag: row.get(1)?,
                        last_modified: row.get(2)?,
                        last_synced_at: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Inserts or updates sync state for an online catalog provider.
    pub fn upsert_provider_sync_state(&mut self, state: &ProviderSyncState) -> Result<()> {
        self.conn.execute(
            "INSERT INTO provider_sync_state (provider, etag, last_modified, last_synced_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider) DO UPDATE SET
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                last_synced_at = excluded.last_synced_at",
            params![
                state.provider,
                state.etag,
                state.last_modified,
                state.last_synced_at,
            ],
        )?;
        Ok(())
    }

    pub fn font_updates(&self) -> Result<Vec<FontUpdate>> {
        let mut stmt = self
            .conn
            .prepare("SELECT slug, source, installed_version, latest_version FROM font_updates")?;
        let rows = stmt.query_map([], |row| {
            Ok(FontUpdate {
                slug: row.get(0)?,
                source: row.get(1)?,
                installed_version: row.get(2)?,
                latest_version: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Saves which fonts have a newer version, and forgets it for those that are `current`.
    pub fn save_font_updates(&mut self, newer: &[FontUpdate], current: &[&str]) -> Result<()> {
        self.batch(|db| {
            for update in newer {
                db.set_font_update(update)?;
            }
            for slug in current {
                db.delete_font_update(slug)?;
            }
            Ok(())
        })
    }

    pub fn set_font_update(&self, update: &FontUpdate) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO font_updates (slug, source, installed_version, latest_version)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                update.slug,
                update.source,
                update.installed_version,
                update.latest_version,
            ],
        )?;
        Ok(())
    }

    pub fn delete_font_update(&self, slug: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM font_updates WHERE slug = ?1", [slug])?;
        Ok(())
    }

    /// Atomically replaces all cached catalog entries for `provider`.
    pub fn replace_provider_catalog_entries(
        &mut self,
        provider: &str,
        entries: &[CatalogCacheRow],
    ) -> Result<()> {
        let tx = self.conn.savepoint()?;
        tx.execute(
            "DELETE FROM catalog_entries WHERE provider = ?1",
            [provider],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO catalog_entries (
                    id, slug, provider, name, designer, license, is_variable,
                    tags_json, metadata_json, fetched_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for entry in entries {
                let tags_json = serde_json::to_string(&entry.tags)?;
                stmt.execute(params![
                    entry.id,
                    entry.slug,
                    entry.provider,
                    entry.name,
                    entry.designer,
                    entry.license.as_str(),
                    i32::from(entry.is_variable),
                    tags_json,
                    entry.metadata_json,
                    entry.fetched_at,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Lists all cached online catalog entries across all providers.
    pub fn list_catalog_entries(&self) -> Result<Vec<CatalogCacheRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, provider, name, designer, license, is_variable,
                    tags_json, metadata_json, fetched_at
             FROM catalog_entries
             ORDER BY slug ASC, provider ASC",
        )?;
        let rows = stmt.query_map([], row_to_catalog_cache_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lists all cached online catalog entries for a single `provider`.
    pub fn list_catalog_entries_by_provider(&self, provider: &str) -> Result<Vec<CatalogCacheRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, provider, name, designer, license, is_variable,
                    tags_json, metadata_json, fetched_at
             FROM catalog_entries
             WHERE provider = ?1
             ORDER BY slug ASC",
        )?;
        let rows = stmt.query_map([provider], row_to_catalog_cache_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

fn row_to_catalog_cache_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogCacheRow> {
    let license_str: String = row.get(5)?;
    let tags_json: String = row.get(7)?;
    let tags: BTreeSet<String> = serde_json::from_str(&tags_json).unwrap_or_default();

    Ok(CatalogCacheRow {
        id: row.get(0)?,
        slug: row.get(1)?,
        provider: row.get(2)?,
        name: row.get(3)?,
        designer: row.get(4)?,
        license: LicenseKind::from_str_lossy(&license_str),
        is_variable: row.get::<_, i32>(6)? != 0,
        tags,
        metadata_json: row.get(8)?,
        fetched_at: row.get(9)?,
    })
}

/// Converts arbitrary user input into a safe FTS5 prefix query (`"tok1"* "tok2"*`).
pub fn sanitize_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .map(|tok| format!("\"{tok}\"*"))
        .collect();

    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn row_to_family_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<FamilySummary> {
    let license_str: String = row.get(6)?;
    let tags_json: String = row.get(10)?;
    let axes_json: String = row.get(11)?;
    let scripts_json: String = row.get(13)?;

    let tags: BTreeSet<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let axes: Vec<AxisInfo> = serde_json::from_str(&axes_json).unwrap_or_default();

    Ok(FamilySummary {
        slug: row.get(0)?,
        name: row.get(1)?,
        designer: row.get(2)?,
        foundry: row.get(3)?,
        source: row.get(4)?,
        source_url: row.get(5)?,
        license: LicenseKind::from_str_lossy(&license_str),
        license_text_file: row.get(7)?,
        notes: row.get(14)?,
        source_font: row.get(15)?,
        is_variable: row.get::<_, i32>(8)? != 0,
        style_count: row.get::<_, i64>(9)? as usize,
        tags,
        axes,
        scripts: serde_json::from_str(&scripts_json).unwrap_or_default(),
        updated_at: row.get(12)?,
    })
}

fn row_to_indexed_file(row: &rusqlite::Row<'_>) -> rusqlite::Result<IndexedFontFile> {
    let format_str: String = row.get(7)?;
    let style_str: String = row.get(13)?;
    let axes_json: String = row.get(15)?;
    let scripts_json: Option<String> = row.get(16)?;
    let axes: Vec<AxisInfo> = serde_json::from_str(&axes_json).unwrap_or_default();

    Ok(IndexedFontFile {
        rel_path: row.get(0)?,
        family_slug: row.get(1)?,
        filename: row.get(2)?,
        size: row.get::<_, i64>(3)? as u64,
        mtime_secs: row.get(4)?,
        mtime_nanos: row.get::<_, i64>(5)? as u32,
        sha256: row.get(6)?,
        format: FontFormat::from_str_lossy(&format_str),
        subfamily: row.get(8)?,
        full_name: row.get(9)?,
        postscript_name: row.get(10)?,
        weight: row.get::<_, i64>(11)? as u16,
        width: row.get::<_, f64>(12)? as f32,
        style: FontStyle::from_str_lossy(&style_str),
        is_variable: row.get::<_, i32>(14)? != 0,
        axes,
        scripts: scripts_json
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default(),
    })
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
