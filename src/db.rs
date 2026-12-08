//! SQLite storage: a small connection pool, the schema, and every query.

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::util::now;

const POOL_MAX: usize = 8;

pub struct Db {
    path: PathBuf,
    inner: Mutex<Inner>,
    cv: Condvar,
}

struct Inner {
    idle: Vec<Connection>,
    total: usize,
}

pub struct PostFields<'a> {
    pub title: &'a str,
    pub slug: &'a str,
    pub dek: &'a str,
    pub body: &'a str,
    pub section: &'a str,
    pub status: &'a str,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Db> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let db = Db {
            path: path.to_path_buf(),
            inner: Mutex::new(Inner {
                idle: Vec::new(),
                total: 0,
            }),
            cv: Condvar::new(),
        };
        let mut conn = db.connect()?;
        // WAL is a property of the database file: set it once, on the first
        // connection, never on every pooled connection (it takes a lock).
        conn.pragma_update(None, "journal_mode", "WAL")?;
        init_schema(&mut conn)?;
        db.checkin(conn);
        Ok(db)
    }

    fn connect(&self) -> rusqlite::Result<Connection> {
        let conn = Connection::open(&self.path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        // Tuned for a small phone: WAL, few fsyncs, a modest page cache.
        conn.execute_batch(
            "PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-2000;
             PRAGMA journal_size_limit=4194304;
             PRAGMA mmap_size=0;",
        )?;
        Ok(conn)
    }

    fn checkout(&self) -> rusqlite::Result<Connection> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(conn) = inner.idle.pop() {
                return Ok(conn);
            }
            if inner.total < POOL_MAX {
                inner.total += 1;
                drop(inner);
                match self.connect() {
                    Ok(conn) => return Ok(conn),
                    Err(e) => {
                        self.inner.lock().unwrap_or_else(|x| x.into_inner()).total -= 1;
                        self.cv.notify_one();
                        return Err(e);
                    }
                }
            }
            inner = self.cv.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn checkin(&self, conn: Connection) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.idle.push(conn);
        self.cv.notify_one();
    }

    pub fn with<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        let mut conn = self.checkout()?;
        let result = f(&mut conn);
        self.checkin(conn);
        result
    }

    // ---- users and sessions -------------------------------------------------

    pub fn create_user(
        &self,
        name: &str,
        password_hash: &str,
        role: &str,
    ) -> rusqlite::Result<Option<i64>> {
        self.with(|c| {
            let exists: Option<i64> = c
                .query_row("SELECT id FROM users WHERE name = ?1", params![name], |r| {
                    r.get(0)
                })
                .optional()?;
            if exists.is_some() {
                return Ok(None);
            }
            c.execute(
                "INSERT INTO users (name, password_hash, role, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![name, password_hash, role, now()],
            )
            .map(|_| Some(c.last_insert_rowid()))
            .or_else(|e| match &e {
                rusqlite::Error::SqliteFailure(code, _)
                    if code.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    Ok(None)
                }
                _ => Err(e),
            })
        })
    }

    pub fn user_by_name(&self, name: &str) -> rusqlite::Result<Option<User>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, name, password_hash, role, created_at FROM users WHERE name = ?1",
                params![name],
                map_user,
            )
            .optional()
        })
    }

    pub fn admin_user(&self) -> rusqlite::Result<Option<User>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, name, password_hash, role, created_at FROM users WHERE role = 'admin' ORDER BY id LIMIT 1",
                [],
                map_user,
            )
            .optional()
        })
    }

    pub fn set_password(&self, user_id: i64, hash: &str) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE users SET password_hash = ?1 WHERE id = ?2",
                params![hash, user_id],
            )?;
            Ok(())
        })
    }

    pub fn create_session(
        &self,
        user_id: i64,
        id: &str,
        csrf: &str,
        expires_at: i64,
    ) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO sessions (id, user_id, csrf, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, user_id, csrf, now(), expires_at],
            )?;
            Ok(())
        })
    }

    pub fn session(&self, id: &str) -> rusqlite::Result<Option<Session>> {
        self.with(|c| {
            c.query_row(
                "SELECT s.csrf, u.id, u.name, u.password_hash, u.role, u.created_at
                 FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.id = ?1 AND s.expires_at > ?2",
                params![id, now()],
                |row| {
                    Ok(Session {
                        csrf: row.get(0)?,
                        user: User {
                            id: row.get(1)?,
                            name: row.get(2)?,
                            password_hash: row.get(3)?,
                            role: row.get(4)?,
                            created_at: row.get(5)?,
                        },
                    })
                },
            )
            .optional()
        })
    }

    pub fn delete_session(&self, id: &str) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    pub fn delete_user_sessions(&self, user_id: i64, except: Option<&str>) -> rusqlite::Result<()> {
        self.with(|c| {
            match except {
                Some(keep) => {
                    c.execute(
                        "DELETE FROM sessions WHERE user_id = ?1 AND id != ?2",
                        params![user_id, keep],
                    )?;
                }
                None => {
                    c.execute("DELETE FROM sessions WHERE user_id = ?1", params![user_id])?;
                }
            }
            Ok(())
        })
    }

    pub fn prune_sessions(&self) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM sessions WHERE expires_at <= ?1",
                params![now()],
            )?;
            Ok(())
        })
    }

    // ---- posts --------------------------------------------------------------

    pub fn create_post(&self, p: &PostFields<'_>) -> rusqlite::Result<i64> {
        self.with(|c| {
            let tx = c.transaction()?;
            let slug = unique_slug(&tx, p.slug, None)?;
            let t = now();
            let published = if p.status == "published" { Some(t) } else { None };
            tx.execute(
                "INSERT INTO posts (slug, title, dek, body, section, status, created_at, updated_at, published_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
                params![slug, p.title, p.dek, p.body, p.section, p.status, t, published],
            )?;
            let id = tx.last_insert_rowid();
            tx.commit()?;
            Ok(id)
        })
    }

    pub fn update_post(&self, id: i64, p: &PostFields<'_>) -> rusqlite::Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            let slug = unique_slug(&tx, p.slug, Some(id))?;
            let t = now();
            let (already_status, already_published): (Option<String>, Option<i64>) = tx
                .query_row(
                    "SELECT status, published_at FROM posts WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .map(|(s, d)| (Some(s), d))
                .unwrap_or((None, None));
            // A story that goes back to draft loses its date; published again,
            // it gets today's, not the date of its first run.
            let published = if p.status == "published" {
                if already_status.as_deref() == Some("published") {
                    already_published.or(Some(t))
                } else {
                    Some(t)
                }
            } else {
                None
            };
            let changed = tx.execute(
                "UPDATE posts SET title=?1, slug=?2, dek=?3, body=?4, section=?5, status=?6, updated_at=?7, published_at=?8 WHERE id=?9",
                params![p.title, slug, p.dek, p.body, p.section, p.status, t, published, id],
            )?;
            if changed == 0 {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
            tx.commit()
        })
    }

    pub fn delete_post(&self, id: i64) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM posts WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    pub fn post_by_id(&self, id: i64) -> rusqlite::Result<Option<Post>> {
        self.with(|c| {
            c.query_row(
                &format!("{POST_SELECT} WHERE p.id = ?1"),
                params![id],
                map_post,
            )
            .optional()
        })
    }

    pub fn published_post_by_slug(&self, slug: &str) -> rusqlite::Result<Option<Post>> {
        self.with(|c| {
            c.query_row(
                &format!("{POST_SELECT} WHERE p.slug = ?1 AND p.status = 'published'"),
                params![slug],
                map_post,
            )
            .optional()
        })
    }

    pub fn list_published(&self, limit: i64, offset: i64) -> rusqlite::Result<Vec<Post>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{POST_SUMMARY} WHERE p.status = 'published' ORDER BY p.published_at DESC, p.id DESC LIMIT ?1 OFFSET ?2"
            ))?;
            let rows = stmt.query_map(params![limit, offset], map_post)?;
            rows.collect()
        })
    }

    /// The front page and the feed need whole bodies; everything else does not.
    pub fn list_published_full(&self, limit: i64, offset: i64) -> rusqlite::Result<Vec<Post>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{POST_SELECT} WHERE p.status = 'published' ORDER BY p.published_at DESC, p.id DESC LIMIT ?1 OFFSET ?2"
            ))?;
            let rows = stmt.query_map(params![limit, offset], map_post)?;
            rows.collect()
        })
    }

    pub fn count_published(&self) -> rusqlite::Result<i64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM posts WHERE status = 'published'",
                [],
                |r| r.get(0),
            )
        })
    }

    pub fn count_drafts(&self) -> rusqlite::Result<i64> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM posts WHERE status = 'draft'",
                [],
                |r| r.get(0),
            )
        })
    }

    pub fn list_all_posts(&self, limit: i64) -> rusqlite::Result<Vec<Post>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{POST_SUMMARY} ORDER BY p.updated_at DESC LIMIT ?1"
            ))?;
            let rows = stmt.query_map(params![limit], map_post)?;
            rows.collect()
        })
    }

    pub fn search_published(&self, q: &str, limit: i64) -> rusqlite::Result<Vec<Post>> {
        let escaped = q
            .trim()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let like = format!("%{escaped}%");
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{POST_SUMMARY} WHERE p.status = 'published' AND (p.title LIKE ?1 ESCAPE '\\' OR p.dek LIKE ?1 ESCAPE '\\' OR p.body LIKE ?1 ESCAPE '\\')
                 ORDER BY p.published_at DESC LIMIT ?2"
            ))?;
            let rows = stmt.query_map(params![like, limit], map_post)?;
            rows.collect()
        })
    }

    pub fn posts_by_tag(&self, tag: &str, limit: i64) -> rusqlite::Result<Vec<Post>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "{POST_SUMMARY} WHERE p.status = 'published' AND p.id IN (
                    SELECT pt.post_id FROM post_tags pt JOIN tags t ON t.id = pt.tag_id WHERE t.name = ?1
                 ) ORDER BY p.published_at DESC LIMIT ?2"
            ))?;
            let rows = stmt.query_map(params![tag, limit], map_post)?;
            rows.collect()
        })
    }

    pub fn set_tags(&self, post_id: i64, tags: &[String]) -> rusqlite::Result<()> {
        self.with(|c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM post_tags WHERE post_id = ?1", params![post_id])?;
            for tag in tags.iter().take(8) {
                let tag = tag.trim();
                if tag.is_empty()
                    || tag.chars().count() > 40
                    || tag == "."
                    || tag == ".."
                    || tag.chars().any(|c| c.is_control() || c == '/' || c == '\\')
                {
                    continue;
                }
                tx.execute(
                    "INSERT OR IGNORE INTO tags (name) VALUES (?1)",
                    params![tag],
                )?;
                let id: i64 =
                    tx.query_row("SELECT id FROM tags WHERE name = ?1", params![tag], |r| {
                        r.get(0)
                    })?;
                tx.execute(
                    "INSERT OR IGNORE INTO post_tags (post_id, tag_id) VALUES (?1, ?2)",
                    params![post_id, id],
                )?;
            }
            tx.commit()
        })
    }

    pub fn tags_for_post(&self, post_id: i64) -> rusqlite::Result<Vec<String>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT t.name FROM tags t JOIN post_tags pt ON pt.tag_id = t.id WHERE pt.post_id = ?1 ORDER BY t.name",
            )?;
            let rows = stmt.query_map(params![post_id], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn tags_with_counts(&self) -> rusqlite::Result<Vec<(String, i64)>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT t.name, COUNT(p.id) FROM tags t
                 JOIN post_tags pt ON pt.tag_id = t.id
                 JOIN posts p ON p.id = pt.post_id AND p.status = 'published'
                 GROUP BY t.id ORDER BY COUNT(p.id) DESC, t.name",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })
    }

    // ---- comments -----------------------------------------------------------

    pub fn add_comment(
        &self,
        post_id: i64,
        user_id: Option<i64>,
        author: &str,
        body: &str,
        ip_hash: &str,
    ) -> rusqlite::Result<i64> {
        self.with(|c| {
            c.execute(
                "INSERT INTO comments (post_id, user_id, author, body, created_at, ip_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![post_id, user_id, author, body, now(), ip_hash],
            )?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn comments_for_post(&self, post_id: i64) -> rusqlite::Result<Vec<Comment>> {
        self.with(|c| {
            let mut stmt = c.prepare_cached(
                "SELECT id, author, body, created_at FROM comments WHERE post_id = ?1 ORDER BY created_at DESC, id DESC LIMIT 200",
            )?;
            let mut rows: Vec<Comment> = stmt.query_map(params![post_id], map_comment)?.collect::<Result<_, _>>()?;
            rows.reverse();
            Ok(rows)
        })
    }

    pub fn recent_comments(&self, limit: i64) -> rusqlite::Result<Vec<CommentWithPost>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT c.id, c.author, c.body, c.created_at, p.title, p.slug
                 FROM comments c JOIN posts p ON p.id = c.post_id
                 WHERE p.status = 'published' ORDER BY c.created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |r| {
                Ok(CommentWithPost {
                    id: r.get(0)?,
                    author: r.get(1)?,
                    body: r.get(2)?,
                    created_at: r.get(3)?,
                    post_title: r.get(4)?,
                    post_slug: r.get(5)?,
                })
            })?;
            rows.collect()
        })
    }

    pub fn all_comments(&self, limit: i64) -> rusqlite::Result<Vec<CommentWithPost>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT c.id, c.author, c.body, c.created_at, p.title, p.slug
                 FROM comments c JOIN posts p ON p.id = c.post_id
                 ORDER BY c.created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |r| {
                Ok(CommentWithPost {
                    id: r.get(0)?,
                    author: r.get(1)?,
                    body: r.get(2)?,
                    created_at: r.get(3)?,
                    post_title: r.get(4)?,
                    post_slug: r.get(5)?,
                })
            })?;
            rows.collect()
        })
    }

    pub fn count_comments(&self) -> rusqlite::Result<i64> {
        self.with(|c| c.query_row("SELECT COUNT(*) FROM comments", [], |r| r.get(0)))
    }

    pub fn delete_comment(&self, id: i64) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM comments WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    // ---- media --------------------------------------------------------------

    pub fn add_media(
        &self,
        filename: &str,
        original_name: &str,
        mime: &str,
        bytes: i64,
    ) -> rusqlite::Result<i64> {
        self.with(|c| {
            c.execute(
                "INSERT INTO media (filename, original_name, mime, bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![filename, original_name, mime, bytes, now()],
            )?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn count_media(&self) -> rusqlite::Result<i64> {
        self.with(|c| c.query_row("SELECT COUNT(*) FROM media", [], |r| r.get(0)))
    }

    pub fn list_media(&self) -> rusqlite::Result<Vec<Media>> {
        self.with(|c| {
            let mut stmt = c.prepare(
                "SELECT id, filename, original_name, mime, bytes, created_at FROM media ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(Media {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    original_name: r.get(2)?,
                    mime: r.get(3)?,
                    bytes: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?;
            rows.collect()
        })
    }

    pub fn media_by_filename(&self, filename: &str) -> rusqlite::Result<Option<Media>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, filename, original_name, mime, bytes, created_at FROM media WHERE filename = ?1",
                params![filename],
                |r| {
                    Ok(Media {
                        id: r.get(0)?,
                        filename: r.get(1)?,
                        original_name: r.get(2)?,
                        mime: r.get(3)?,
                        bytes: r.get(4)?,
                        created_at: r.get(5)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn media_by_id(&self, id: i64) -> rusqlite::Result<Option<Media>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, filename, original_name, mime, bytes, created_at FROM media WHERE id = ?1",
                params![id],
                |r| {
                    Ok(Media {
                        id: r.get(0)?,
                        filename: r.get(1)?,
                        original_name: r.get(2)?,
                        mime: r.get(3)?,
                        bytes: r.get(4)?,
                        created_at: r.get(5)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn delete_media(&self, id: i64) -> rusqlite::Result<Option<Media>> {
        self.with(|c| {
            let m = c
                .query_row(
                    "SELECT id, filename, original_name, mime, bytes, created_at FROM media WHERE id = ?1",
                    params![id],
                    |r| {
                        Ok(Media {
                            id: r.get(0)?,
                            filename: r.get(1)?,
                            original_name: r.get(2)?,
                            mime: r.get(3)?,
                            bytes: r.get(4)?,
                            created_at: r.get(5)?,
                        })
                    },
                )
                .optional()?;
            if m.is_some() {
                c.execute("DELETE FROM media WHERE id = ?1", params![id])?;
            }
            Ok(m)
        })
    }

    // ---- settings -----------------------------------------------------------

    pub fn setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }
}

const POST_SELECT: &str = "SELECT p.id, p.slug, p.title, p.dek, p.body, p.section, p.status, p.created_at, p.updated_at, p.published_at,
    (SELECT COUNT(*) FROM comments c WHERE c.post_id = p.id) FROM posts p";

/// The same shape without the body: lists, the archive and the desk never show it.
const POST_SUMMARY: &str = "SELECT p.id, p.slug, p.title, p.dek, '' AS body, p.section, p.status, p.created_at, p.updated_at, p.published_at,
    (SELECT COUNT(*) FROM comments c WHERE c.post_id = p.id) FROM posts p";

fn map_post(row: &rusqlite::Row<'_>) -> rusqlite::Result<Post> {
    Ok(Post {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        dek: row.get(3)?,
        body: row.get(4)?,
        section: row.get(5)?,
        status: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        published_at: row.get(9)?,
        comments: row.get(10)?,
    })
}

fn map_user(row: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        name: row.get(1)?,
        password_hash: row.get(2)?,
        role: row.get(3)?,
        created_at: row.get(4)?,
    })
}

fn map_comment(row: &rusqlite::Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: row.get(0)?,
        author: row.get(1)?,
        body: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn unique_slug(conn: &Connection, base: &str, except_id: Option<i64>) -> rusqlite::Result<String> {
    let base = if base.is_empty() { "post" } else { base };
    let mut candidate = base.to_string();
    let mut n = 2;
    loop {
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM posts WHERE slug = ?1 AND (?2 IS NULL OR id != ?2)",
                params![candidate, except_id],
                |r| r.get(0),
            )
            .optional()?;
        if existing.is_none() {
            return Ok(candidate);
        }
        candidate = format!("{base}-{n}");
        n += 1;
        if n > 10_000 {
            return Ok(format!("{base}-{}", now()));
        }
    }
}

fn init_schema(conn: &mut Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == 0 {
        conn.execute_batch(
            "BEGIN;
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'reader' CHECK (role IN ('admin','reader')),
            created_at INTEGER NOT NULL
        ) STRICT;
        CREATE TABLE IF NOT EXISTS posts (
            id INTEGER PRIMARY KEY,
            slug TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            dek TEXT NOT NULL DEFAULT '',
            body TEXT NOT NULL DEFAULT '',
            section TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published')),
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            published_at INTEGER
        ) STRICT;
        CREATE INDEX IF NOT EXISTS posts_published ON posts(status, published_at DESC);
        CREATE TABLE IF NOT EXISTS tags (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE
        ) STRICT;
        CREATE TABLE IF NOT EXISTS post_tags (
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (post_id, tag_id)
        ) STRICT;
        CREATE TABLE IF NOT EXISTS comments (
            id INTEGER PRIMARY KEY,
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            author TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            ip_hash TEXT NOT NULL DEFAULT ''
        ) STRICT;
        CREATE INDEX IF NOT EXISTS comments_post ON comments(post_id, created_at);
        CREATE TABLE IF NOT EXISTS media (
            id INTEGER PRIMARY KEY,
            filename TEXT NOT NULL UNIQUE,
            original_name TEXT NOT NULL,
            mime TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            created_at INTEGER NOT NULL
        ) STRICT;
        CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY,
            user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            csrf TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX IF NOT EXISTS sessions_expiry ON sessions(expires_at);
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        ) STRICT;
        PRAGMA user_version = 1;
        COMMIT;",
        )?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS post_tags_tag ON post_tags(tag_id, post_id);
         CREATE INDEX IF NOT EXISTS comments_created ON comments(created_at DESC);
         CREATE INDEX IF NOT EXISTS posts_updated ON posts(updated_at DESC);
         PRAGMA analysis_limit=400;
         PRAGMA optimize;",
    )?;
    Ok(())
}

// ---- models -----------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub password_hash: String,
    pub role: String,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub csrf: String,
    pub user: User,
}

#[derive(Clone, Debug)]
pub struct Post {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub dek: String,
    pub body: String,
    pub section: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub published_at: Option<i64>,
    pub comments: i64,
}

impl Post {
    pub fn public_date(&self) -> i64 {
        self.published_at.unwrap_or(self.updated_at)
    }
}

#[derive(Clone, Debug)]
pub struct Comment {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct CommentWithPost {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub created_at: i64,
    pub post_title: String,
    pub post_slug: String,
}

#[derive(Clone, Debug)]
pub struct Media {
    pub id: i64,
    pub filename: String,
    pub original_name: String,
    pub mime: String,
    pub bytes: i64,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Db, PathBuf) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("inkrun-test-{}-{}-{n}", std::process::id(), now()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.db");
        (Db::open(&path).unwrap(), dir)
    }

    #[test]
    fn posts_tags_comments_round_trip() {
        let (db, dir) = temp_db();
        let id = db
            .create_post(&PostFields {
                title: "First",
                slug: "first",
                dek: "A note",
                body: "Hello **world**",
                section: "News",
                status: "published",
            })
            .unwrap();
        let post = db.published_post_by_slug("first").unwrap().unwrap();
        assert_eq!(post.id, id);
        assert_eq!(post.comments, 0);
        db.set_tags(id, &["Termux".into(), "Rust".into(), "Termux".into()])
            .unwrap();
        assert_eq!(db.tags_for_post(id).unwrap(), vec!["Rust", "Termux"]);
        let tags = db.tags_with_counts().unwrap();
        assert_eq!(tags.len(), 2);
        db.add_comment(id, None, "A reader", "Nice paper.", "iphash")
            .unwrap();
        assert_eq!(db.comments_for_post(id).unwrap().len(), 1);
        assert_eq!(
            db.published_post_by_slug("first")
                .unwrap()
                .unwrap()
                .comments,
            1
        );
        assert_eq!(db.search_published("world", 10).unwrap().len(), 1);
        assert_eq!(db.posts_by_tag("rust", 10).unwrap().len(), 1);
        db.delete_post(id).unwrap();
        assert!(db.published_post_by_slug("first").unwrap().is_none());
        assert_eq!(db.count_comments().unwrap(), 0, "comments cascade");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn slugs_stay_unique() {
        let (db, dir) = temp_db();
        db.create_post(&PostFields {
            title: "A",
            slug: "same",
            dek: "",
            body: "",
            section: "",
            status: "draft",
        })
        .unwrap();
        db.create_post(&PostFields {
            title: "B",
            slug: "same",
            dek: "",
            body: "",
            section: "",
            status: "draft",
        })
        .unwrap();
        let all = db.list_all_posts(10).unwrap();
        let mut slugs: Vec<_> = all.iter().map(|p| p.slug.clone()).collect();
        slugs.sort();
        assert_eq!(slugs, vec!["same", "same-2"]);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn users_and_sessions() {
        let (db, dir) = temp_db();
        let id = db.create_user("Vaibhav", "hash", "admin").unwrap().unwrap();
        assert!(
            db.create_user("Vaibhav", "hash", "admin")
                .unwrap()
                .is_none()
        );
        db.create_session(id, "sid", "csrf", now() + 3600).unwrap();
        let s = db.session("sid").unwrap().unwrap();
        assert_eq!(s.user.name, "Vaibhav");
        assert_eq!(s.csrf, "csrf");
        db.delete_session("sid").unwrap();
        assert!(db.session("sid").unwrap().is_none());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
