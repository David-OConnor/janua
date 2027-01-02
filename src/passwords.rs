use std::{
    fmt::Write as _,
    fs::File,
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use aws_lc_rs::{digest, pbkdf2};
use aws_lc_sqlcipher as _;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use keyring_core::api::CredentialStoreApi;
use rand::{RngExt, rand_core::UnwrapErr, rngs::SysRng};
use rusqlite::{Connection, MAIN_DB, OpenFlags, TransactionBehavior, params};
use tempfile::NamedTempFile;
use url::Url;
use zeroize::Zeroizing;

const SCHEMA: &str = "
    CREATE TABLE logins (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        origin TEXT NOT NULL,
        username TEXT NOT NULL,
        password TEXT NOT NULL CHECK(length(password) > 0),
        notes TEXT NOT NULL,
        created INTEGER NOT NULL DEFAULT (unixepoch()),
        modified INTEGER NOT NULL DEFAULT (unixepoch()),
        last_used INTEGER
    ) STRICT;
    CREATE UNIQUE INDEX account ON logins(origin, username) WHERE origin != '';
    CREATE UNIQUE INDEX application ON logins(name, username) WHERE origin = '';
    PRAGMA user_version = 1;";

pub struct Vault {
    db: Connection,
    path: PathBuf,
}

pub struct Login {
    pub id: i64,
    pub name: String,
    pub page_title: Option<String>,
    pub origin: String,
    pub username: String,
    pub created: i64,
    pub modified: i64,
    pub last_used: Option<i64>,
}

impl Login {
    pub fn host(&self) -> &str {
        self.origin
            .split_once("://")
            .map_or(&self.origin, |(_, host)| host)
    }

    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            return self.page_title.as_deref().unwrap_or_else(|| self.host());
        }

        &self.name
    }
}

#[derive(Default)]
pub struct Entry {
    pub name: String,
    pub origin: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub notes: Zeroizing<String>,
}

fn origin(input: &str) -> Result<String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(String::new());
    }

    let url = if input.contains("://") {
        Url::parse(input)
    } else {
        Url::parse(&format!("https://{input}"))
    }
    .context("Enter a valid website address.")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none(),
        "Enter an HTTP or HTTPS address without credentials."
    );

    Ok(url.origin().ascii_serialization())
}

pub fn generate() -> Zeroizing<String> {
    const CHARS: &[u8] =
        b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!#%+,-.:=?@_";
    let mut rng = UnwrapErr(SysRng);
    let mut password = Zeroizing::new(String::with_capacity(24));
    for _ in 0..24 {
        password.push(CHARS[rng.random_range(0..CHARS.len())] as char);
    }

    password
}

fn connect(path: &Path, key: &str, flags: OpenFlags) -> Result<Connection> {
    ensure!(!key.is_empty(), "Enter the primary password.");

    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.key(Some(MAIN_DB), key, false)?;
    let version: String = db
        .pragma_query_one(None, "cipher_version")
        .context("SQLCipher unavailable.")?;
    ensure!(!version.is_empty(), "SQLCipher unavailable.");

    db.execute_batch(
        "PRAGMA cipher_memory_security = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA trusted_schema = OFF;",
    )?;

    Ok(db)
}

fn open(path: &Path, key: &str, flags: OpenFlags) -> Result<Connection> {
    let db = connect(path, key, flags)?;
    let version: i64 = db
        .pragma_query_one(None, "user_version")
        .context("Incorrect primary password or damaged password file.")?;
    ensure!(version == 1, "Unsupported password file.");
    db.prepare(
        "SELECT id, name, origin, username, password, notes, created, modified, last_used
         FROM logins LIMIT 0",
    )?;

    Ok(db)
}

fn credential(path: &Path) -> Result<keyring_core::Entry> {
    let hash = digest::digest(&digest::SHA256, path.as_os_str().as_encoded_bytes());
    let profile = URL_SAFE_NO_PAD.encode(hash.as_ref());

    #[cfg(windows)]
    let (store, options) = (
        windows_native_keyring_store::Store::new()?,
        [("persistence", "Local")].into(),
    );
    #[cfg(target_os = "linux")]
    let (store, options) = (
        zbus_secret_service_keyring_store::Store::new()?,
        [("label", "Janua Passwords")].into(),
    );
    #[cfg(target_os = "macos")]
    let (store, options) = (
        apple_native_keyring_store::keychain::Store::new()?,
        Default::default(),
    );

    Ok(store.build("Janua Passwords", &profile, Some(&options))?)
}

const MIN_PRIMARY_CHARS: usize = 6;

pub fn primary_password_hint() -> String {
    format!("Use at least {MIN_PRIMARY_CHARS} characters.")
}

pub fn check_new_key(key: &str) -> Result<()> {
    ensure!(
        key.trim().chars().count() >= MIN_PRIMARY_CHARS,
        primary_password_hint()
    );

    // SQLCipher reserves hex literals for raw keys, with or without a salt.
    let raw_key = matches!(key.len(), 67 | 99)
        && (key.starts_with("x'") || key.starts_with("X'"))
        && key.ends_with('\'');
    ensure!(!raw_key, "Choose a different primary password prefix.");

    Ok(())
}

impl Vault {
    pub fn create(path: &Path, key: &str) -> Result<Self> {
        check_new_key(key)?;

        let temp =
            NamedTempFile::new_in(path.parent().context("Invalid vault path.")?)?.into_temp_path();
        let db = connect(&temp, key, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.execute_batch(SCHEMA)?;
        drop(db);
        temp.persist_noclobber(path)?;

        Self::unlock(path, key)
    }

    pub fn unlock(path: &Path, key: &str) -> Result<Self> {
        let db = open(path, key, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "secure_delete", true)?;

        Ok(Self {
            db,
            path: path.to_owned(),
        })
    }

    pub fn unlock_remembered(path: &Path) -> Result<Self> {
        let key = Zeroizing::new(credential(path)?.get_secret()?);

        Self::unlock(path, str::from_utf8(&key)?)
    }

    pub fn remember(&self, password: &str) -> Result<()> {
        ensure!(!password.is_empty(), "Enter the primary password.");

        // Derive and verify the vault-specific SQLCipher key before saving it.
        let algorithm: String = self.db.pragma_query_one(None, "cipher_kdf_algorithm")?;
        ensure!(
            algorithm == "PBKDF2_HMAC_SHA512",
            "Unsupported vault key format."
        );
        let iterations: String = self.db.pragma_query_one(None, "kdf_iter")?;
        let salt: String = self.db.pragma_query_one(None, "cipher_salt")?;
        let salt: Vec<u8> = self.db.query_row("SELECT unhex(?)", [salt], |r| r.get(0))?;

        let mut bytes = Zeroizing::new([0; 32]);
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA512,
            iterations.parse()?,
            &salt,
            password.as_bytes(),
            &mut *bytes,
        );

        let mut key = Zeroizing::new(String::with_capacity(67));
        key.push_str("x'");
        for byte in bytes.iter() {
            write!(key, "{byte:02x}")?;
        }
        key.push('\'');
        open(&self.path, &key, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

        let entry = credential(&self.path).context("Could not access the system keyring.")?;

        entry
            .set_secret(key.as_bytes())
            .context("Could not save the unlock key in the system keyring.")
    }

    pub fn forget(&self) -> Result<()> {
        match credential(&self.path)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn change_key(&mut self, current: &str, new: &str) -> Result<()> {
        check_new_key(new)?;
        open(&self.path, current, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        self.db.key(Some(MAIN_DB), new, true)?;

        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Login>> {
        let mut stmt = self.db.prepare(
            "SELECT id, name, origin, username, created, modified, last_used FROM logins",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Login {
                id: row.get(0)?,
                name: row.get(1)?,
                page_title: None,
                origin: row.get(2)?,
                username: row.get(3)?,
                created: row.get(4)?,
                modified: row.get(5)?,
                last_used: row.get(6)?,
            })
        })?;

        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn entry(&self, id: i64) -> Result<Entry> {
        let entry = self.db.query_row(
            "SELECT name, origin, username, password, notes FROM logins WHERE id = ?",
            [id],
            |row| {
                Ok(Entry {
                    name: row.get(0)?,
                    origin: row.get(1)?,
                    username: row.get(2)?,
                    password: Zeroizing::new(row.get(3)?),
                    notes: Zeroizing::new(row.get(4)?),
                })
            },
        )?;

        Ok(entry)
    }

    pub fn save(&self, id: Option<i64>, entry: &Entry) -> Result<i64> {
        let name = entry.name.trim();
        let origin = origin(&entry.origin)?;
        ensure!(
            !origin.is_empty() || !name.is_empty(),
            "Enter a website or application name."
        );
        ensure!(!entry.password.is_empty(), "Enter a password.");

        let sql = if id.is_some() {
            "UPDATE logins SET name=?1, origin=?2, username=?3, password=?4, notes=?5,
             modified=unixepoch() WHERE id=?6"
        } else {
            "INSERT INTO logins(name, origin, username, password, notes, id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
        };
        let result = self.db.execute(
            sql,
            params![
                name,
                origin,
                entry.username,
                *entry.password,
                *entry.notes,
                id
            ],
        );
        if let Err(err) = &result
            && err.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
        {
            anyhow::bail!("This account already exists. Edit the saved entry instead.");
        }

        ensure!(result? == 1, "This account no longer exists.");

        Ok(id.unwrap_or_else(|| self.db.last_insert_rowid()))
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM logins WHERE id = ?", [id])?;

        Ok(())
    }

    pub fn mark_used(&self, id: i64) -> Result<()> {
        self.db.execute(
            "UPDATE logins SET last_used = unixepoch() WHERE id = ?",
            [id],
        )?;

        Ok(())
    }

    pub fn backup(&mut self, destination: &Path) -> Result<()> {
        let mut file =
            NamedTempFile::new_in(destination.parent().context("Invalid backup path.")?)?;

        // Keep the encrypted main file stable throughout the copy.
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let journal: String = tx.pragma_query_one(None, "journal_mode")?;
        ensure!(journal == "delete", "Unexpected journal mode.");

        let mut source = File::open(&self.path)?;
        io::copy(&mut source, &mut file)?;
        tx.commit()?;
        file.as_file().sync_all()?;
        file.persist_noclobber(destination)
            .context("Choose a new filename for the backup.")?;

        Ok(())
    }

    pub fn restore(&mut self, path: &Path, key: &str) -> Result<usize> {
        let backup = open(path, key, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut query = backup.prepare(
            "SELECT name, origin, username, password, notes, created, modified, last_used FROM logins",
        )?;
        let mut rows = query.query([])?;
        let tx = self.db.transaction()?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            let address = row.get_ref(1)?.as_str()?;
            ensure!(origin(address)? == address, "Invalid website in backup.");

            count += tx.execute(
                "INSERT INTO logins(name, origin, username, password, notes, created, modified, last_used)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
                rusqlite::params_from_iter((0..8).map(|i| row.get_ref_unwrap(i))),
            )?;
        }
        tx.commit()?;

        Ok(count)
    }
}
