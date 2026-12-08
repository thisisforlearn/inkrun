//! The application: configuration, routing, authentication and the handlers
//! for the public paper and the editor's desk.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::auth::{
    constant_time_eq, hash_password, random_csrf, random_hex, random_token, sha256, verify_password,
};
use crate::db::{Db, Post, PostFields, Session};
use crate::http::{FormData, Request, Response, cookie_header};
use crate::md;
use crate::util::{
    clean_name, format_rfc2822, html_escape as esc, now, plain_excerpt, reserved_name, slugify,
    url_encode,
};
use crate::views::{self, Page};

pub struct Config {
    pub data_dir: PathBuf,
    pub site_name: String,
    pub tagline: String,
    pub secure_cookies: bool,
    pub admin_password: Option<String>,
    pub base_url: Option<String>,
    pub trust_proxy: bool,
}

pub struct App {
    pub db: Db,
    pub config: Config,
    pub media_dir: PathBuf,
    limiter: RateLimiter,
}

impl App {
    pub fn new(db: Db, config: Config) -> App {
        let media_dir = config.data_dir.join("media");
        let _ = std::fs::create_dir_all(&media_dir);
        App {
            db,
            config,
            media_dir,
            limiter: RateLimiter::default(),
        }
    }

    pub fn bootstrap_admin(&self) {
        if self.db.admin_user().unwrap_or(None).is_some() {
            return;
        }
        let from_env = self
            .config
            .admin_password
            .clone()
            .or_else(|| std::env::var("INKRUN_ADMIN_PASSWORD").ok())
            .filter(|p| p.len() >= 8);
        let (password, generated) = match from_env {
            Some(p) => (p, false),
            None => (random_hex(9), true),
        };
        let hash = hash_password(&password);
        match self.db.create_user("Vaibhav", &hash, "admin") {
            Ok(Some(_)) => {
                if generated {
                    println!("┌──────────────────────────────────────────────────────┐");
                    println!("│ inkrun: the desk password was generated for you      │");
                    println!("│ password: {password:<42} │");
                    println!("│ change it at /account once you are signed in          │");
                    println!("└──────────────────────────────────────────────────────┘");
                } else {
                    println!("inkrun: the desk is ready for Vaibhav");
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("inkrun: could not create the first account: {e}"),
        }
    }

    pub fn handle(&self, req: &mut Request) -> Response {
        let segs: Vec<&str> = req
            .path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let method = req.method.as_str();
        let get = method == "GET" || method == "HEAD";
        if !get && method != "POST" {
            return Response::text(405, "Method not allowed");
        }

        // Assets never touch the database, and never carry a session.
        match (get, segs.as_slice()) {
            (true, ["static", rest @ ..]) => return self.static_asset(req, rest),
            (true, ["media", file]) => return self.media_file(req, file),
            (true, ["robots.txt"]) => {
                return Response::text(200, "User-agent: *\nAllow: /\n")
                    .cache("public, max-age=86400");
            }
            _ => {}
        }

        let session = req
            .cookie("inkrun_session")
            .and_then(|sid| self.db.session(&sid).ok().flatten());
        let user = session.as_ref().map(|s| s.user.clone());
        let csrf = session.as_ref().map(|s| s.csrf.clone());
        let base_url = self
            .config
            .base_url
            .clone()
            .unwrap_or_else(|| req.base_url());
        let page = Page {
            site: &self.config.site_name,
            tagline: &self.config.tagline,
            base_url: &base_url,
            path: &req.path,
            user: user.as_ref(),
            csrf: csrf.as_deref(),
        };

        let mut resp = match (get, method, segs.as_slice()) {
            (true, _, []) => self.home(req, &page),
            (true, _, ["post", slug]) => self.post_page(req, &page, slug),
            (false, "POST", ["post", slug, "comments"]) => self.add_comment(req, &page, slug),
            (true, _, ["archive"]) => self.archive(req, &page),
            (true, _, ["tags"]) => self.tags(req, &page),
            (true, _, ["tags", tag]) => self.tag(req, &page, tag),
            (true, _, ["search"]) => self.search(req, &page),
            (true, _, ["about"]) => self.about(req, &page),
            (true, _, ["rss.xml"]) => self.rss(req),
            (true, _, ["login"]) => self.login_page(req, &page, ""),
            (false, "POST", ["login"]) => self.login(req, &page),
            (true, _, ["register"]) => self.register_page(req, &page, "", ""),
            (false, "POST", ["register"]) => self.register(req, &page),
            (false, "POST", ["logout"]) => self.logout(req, &page),
            (true, _, ["account"]) => self.account_page(req, &page, "", ""),
            (false, "POST", ["account", "password"]) => self.change_password(req, &page),
            (true, _, ["admin"]) => self.admin_home(req, &page),
            (true, _, ["admin", "login"]) => self.admin_login_page(req, &page, ""),
            (false, "POST", ["admin", "login"]) => self.admin_login(req, &page),
            (false, "POST", ["admin", "logout"]) => self.logout(req, &page),
            (true, _, ["admin", "posts"]) => self.admin_posts(req, &page),
            (true, _, ["admin", "posts", "new"]) => self.admin_editor(req, &page, None),
            (true, _, ["admin", "posts", id, "edit"]) => match parse_id(id) {
                Some(id) => self.admin_editor(req, &page, Some(id)),
                None => self.admin_not_found(&page),
            },
            (false, "POST", ["admin", "posts", "save"]) => self.admin_save(req, &page),
            (false, "POST", ["admin", "posts", id, "delete"]) => {
                self.admin_delete_post(req, &page, parse_id(id))
            }
            (false, "POST", ["admin", "preview"]) => self.admin_preview(req, &page),
            (true, _, ["admin", "media"]) => self.admin_media(req, &page),
            (false, "POST", ["admin", "media"]) => self.admin_upload(req, &page),
            (false, "POST", ["admin", "media", id, "delete"]) => {
                self.admin_delete_media(req, &page, parse_id(id))
            }
            (false, "POST", ["admin", "media", id, "portrait"]) => {
                self.admin_set_portrait(req, &page, parse_id(id))
            }
            (true, _, ["admin", "comments"]) => self.admin_comments(req, &page),
            (false, "POST", ["admin", "comments", id, "delete"]) => {
                self.admin_delete_comment(req, &page, parse_id(id))
            }
            _ => self.not_found(req, &page),
        };
        if req.is_secure() {
            resp = resp.with_header("Strict-Transport-Security", "max-age=31536000");
        }
        resp
    }

    fn site_name(&self) -> &str {
        &self.config.site_name
    }

    // ---- public pages -------------------------------------------------------

    fn home(&self, _req: &Request, page: &Page<'_>) -> Response {
        let mut lead_list = self.db.list_published_full(7, 0).unwrap_or_default();
        let mut it = lead_list.drain(..);
        let lead = it.next();
        let recent: Vec<Post> = it.collect();
        let tags = self.db.tags_with_counts().unwrap_or_default();
        let letters = self.db.recent_comments(3).unwrap_or_default();
        let html = views::front_page(page, lead.as_ref(), &recent, &tags, &letters);
        html_response(html)
    }

    fn post_page(&self, req: &Request, page: &Page<'_>, slug: &str) -> Response {
        let Some(post) = self.db.published_post_by_slug(slug).ok().flatten() else {
            return self.not_found(req, page);
        };
        let comments = self.db.comments_for_post(post.id).unwrap_or_default();
        let (msg, kind) = match req.param("note") {
            Some("ok") => ("Your note is in the margin.", "ok"),
            Some("slow") => (
                "That was quick. Give the ink a moment before the next note.",
                "error",
            ),
            Some("bad") => ("The note needs a name and a few words.", "error"),
            _ => ("", ""),
        };
        html_response(views::article_page(page, &post, &comments, msg, kind))
    }

    fn add_comment(&self, req: &Request, page: &Page<'_>, slug: &str) -> Response {
        if !same_origin(req) {
            return Response::text(403, "Cross-site form submissions are not accepted.");
        }
        let Some(post) = self.db.published_post_by_slug(slug).ok().flatten() else {
            return self.not_found(req, page);
        };
        let form = req.form();
        if form
            .fields
            .get("website")
            .is_some_and(|v| !v.trim().is_empty())
        {
            return Response::redirect(&format!("/post/{}?note=bad#notes", url_encode(&post.slug)));
        }
        let session = req
            .cookie("inkrun_session")
            .and_then(|sid| self.db.session(&sid).ok().flatten());
        let author = match &session {
            Some(s) => s.user.name.clone(),
            None => clean_name(form.fields.get("author").map(|s| s.as_str()).unwrap_or("")),
        };
        let body = form
            .fields
            .get("body")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if author.is_empty()
            || author.chars().count() > 60
            || body.is_empty()
            || body.chars().count() > 4000
        {
            return Response::redirect(&format!("/post/{}?note=bad#notes", url_encode(&post.slug)));
        }
        if session.is_none()
            && (reserved_name(&author) || matches!(self.db.user_by_name(&author), Ok(Some(_))))
        {
            return Response::redirect(&format!("/post/{}?note=bad#notes", url_encode(&post.slug)));
        }
        let ip = client_ip(req, self.config.trust_proxy);
        if !self
            .limiter
            .allow(&format!("comment:{ip}"), 3, Duration::from_secs(120))
        {
            return Response::redirect(&format!(
                "/post/{}?note=slow#notes",
                url_encode(&post.slug)
            ));
        }
        let ip_hash = crate::auth::hex_encode(&sha256(ip.as_bytes()));
        match self.db.add_comment(
            post.id,
            session.as_ref().map(|s| s.user.id),
            &author,
            &body,
            &ip_hash,
        ) {
            Ok(_) => Response::redirect(&format!("/post/{}?note=ok#notes", url_encode(&post.slug))),
            Err(_) => {
                Response::redirect(&format!("/post/{}?note=bad#notes", url_encode(&post.slug)))
            }
        }
    }

    fn archive(&self, _req: &Request, page: &Page<'_>) -> Response {
        let posts = self.db.list_published(500, 0).unwrap_or_default();
        html_response(views::archive_page(page, &posts))
    }

    fn tags(&self, _req: &Request, page: &Page<'_>) -> Response {
        let tags = self.db.tags_with_counts().unwrap_or_default();
        html_response(views::tags_page(page, &tags))
    }

    fn tag(&self, req: &Request, page: &Page<'_>, tag: &str) -> Response {
        if tag.chars().count() > 40 {
            return self.not_found(req, page);
        }
        let posts = self.db.posts_by_tag(tag, 100).unwrap_or_default();
        if posts.is_empty() {
            return self.not_found(req, page);
        }
        html_response(views::tag_page(page, tag, &posts))
    }

    fn search(&self, req: &Request, page: &Page<'_>) -> Response {
        let q: String = req
            .param("q")
            .unwrap_or("")
            .trim()
            .chars()
            .take(100)
            .collect();
        let posts = if q.is_empty() {
            Vec::new()
        } else {
            self.db.search_published(&q, 50).unwrap_or_default()
        };
        html_response(views::search_page(page, &q, &posts))
    }

    fn about(&self, _req: &Request, page: &Page<'_>) -> Response {
        let portrait = self
            .db
            .setting("portrait")
            .ok()
            .flatten()
            .and_then(|f| self.db.media_by_filename(&f).ok().flatten());
        html_response(views::about_page(page, portrait.as_ref()))
    }

    fn not_found(&self, _req: &Request, page: &Page<'_>) -> Response {
        let mut r = html_response(views::not_found_page(page));
        r.status = 404;
        r
    }

    // ---- reader accounts ----------------------------------------------------

    fn login_page(&self, req: &Request, page: &Page<'_>, error: &str) -> Response {
        let next = safe_next(req.param("next").unwrap_or("/"));
        html_response(views::reader_login_page(page, error, next, false))
    }

    fn register_page(&self, _req: &Request, page: &Page<'_>, error: &str, name: &str) -> Response {
        html_response(views::reader_register_page(page, error, name))
    }

    fn login(&self, req: &Request, page: &Page<'_>) -> Response {
        if !same_origin(req) {
            return Response::text(403, "Cross-site form submissions are not accepted.");
        }
        let form = req.form();
        let name = clean_name(form.fields.get("name").map(|s| s.as_str()).unwrap_or(""));
        let password = form
            .fields
            .get("password")
            .map(|s| s.as_str())
            .unwrap_or("");
        let next = safe_next(form.fields.get("next").map(|s| s.as_str()).unwrap_or("/"));
        let ip = client_ip(req, self.config.trust_proxy);
        if !self
            .limiter
            .allow(&format!("login:{ip}"), 8, Duration::from_secs(60))
        {
            return html_response(views::reader_login_page(
                page,
                "Too many attempts. Wait a minute.",
                next,
                false,
            ));
        }
        if password.len() > 200 {
            return html_response(views::reader_login_page(
                page,
                "That name and password do not match.",
                next,
                false,
            ));
        }
        match self.db.user_by_name(&name).ok().flatten() {
            Some(u) if verify_password(password, &u.password_hash) => {
                let cookie = self.start_session(req, u.id);
                self.with_session_cookie(Response::redirect(next), cookie)
            }
            Some(_) => html_response(views::reader_login_page(
                page,
                "That name and password do not match.",
                next,
                false,
            )),
            None => {
                // The same KDF work as a real check, so the reply time does not
                // tell a stranger which names exist.
                let _ = hash_password(password);
                html_response(views::reader_login_page(
                    page,
                    "That name and password do not match.",
                    next,
                    false,
                ))
            }
        }
    }

    fn register(&self, req: &Request, page: &Page<'_>) -> Response {
        if !same_origin(req) {
            return Response::text(403, "Cross-site form submissions are not accepted.");
        }
        let form = req.form();
        let name = clean_name(form.fields.get("name").map(|s| s.as_str()).unwrap_or(""));
        let password = form
            .fields
            .get("password")
            .map(|s| s.as_str())
            .unwrap_or("");
        let ip = client_ip(req, self.config.trust_proxy);
        if !self
            .limiter
            .allow(&format!("register:{ip}"), 5, Duration::from_secs(300))
        {
            return html_response(views::reader_register_page(
                page,
                "Too many accounts from here. Try later.",
                &name,
            ));
        }
        let valid_name = !name.is_empty() && name.chars().count() <= 60 && !reserved_name(&name);
        if !valid_name {
            return html_response(views::reader_register_page(
                page,
                "Pick a name under 60 characters (that one is the editor's).",
                &name,
            ));
        }
        if password.len() < 8 || password.len() > 200 {
            return html_response(views::reader_register_page(
                page,
                "The password needs eight characters or more.",
                &name,
            ));
        }
        let hash = hash_password(password);
        match self.db.create_user(&name, &hash, "reader") {
            Ok(Some(id)) => {
                let cookie = self.start_session(req, id);
                self.with_session_cookie(Response::redirect("/"), cookie)
            }
            Ok(None) => html_response(views::reader_register_page(
                page,
                "That name is taken.",
                &name,
            )),
            Err(_) => html_response(views::reader_register_page(
                page,
                "The account could not be made.",
                &name,
            )),
        }
    }

    fn logout(&self, req: &Request, page: &Page<'_>) -> Response {
        if !csrf_ok(page, &req.form()) {
            return Response::text(403, "Forbidden");
        }
        if let Some(sid) = req.cookie("inkrun_session") {
            let _ = self.db.delete_session(&sid);
        }
        Response::redirect("/").cookie(&cookie_header(
            "inkrun_session",
            "",
            Some(0),
            self.secure(req),
        ))
    }

    fn account_page(&self, _req: &Request, page: &Page<'_>, msg: &str, kind: &str) -> Response {
        let Some(user) = page.user else {
            return Response::redirect("/login?next=/account");
        };
        html_response(views::account_page(page, user, msg, kind))
    }

    fn change_password(&self, req: &Request, page: &Page<'_>) -> Response {
        let Some(session) = self.session(req) else {
            return Response::redirect("/login?next=/account");
        };
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        let current = form.fields.get("current").map(|s| s.as_str()).unwrap_or("");
        let new = form.fields.get("new").map(|s| s.as_str()).unwrap_or("");
        if !verify_password(current, &session.user.password_hash) {
            return self.account_page(req, page, "The current password is not right.", "error");
        }
        if new.len() < 8 || new.len() > 200 {
            return self.account_page(
                req,
                page,
                "The new password needs eight characters or more.",
                "error",
            );
        }
        let hash = hash_password(new);
        if self.db.set_password(session.user.id, &hash).is_err() {
            return self.account_page(
                req,
                page,
                "The password could not be saved. Try again.",
                "error",
            );
        }
        if self
            .db
            .delete_user_sessions(session.user.id, req.cookie("inkrun_session").as_deref())
            .is_err()
        {
            return self.account_page(
                req,
                page,
                "The password changed, but the other sessions could not be ended.",
                "error",
            );
        }
        self.account_page(
            req,
            page,
            "Password changed. Other devices were signed out.",
            "ok",
        )
    }

    fn start_session(&self, req: &Request, user_id: i64) -> Option<String> {
        let id = random_token();
        let csrf = random_csrf();
        let expires = now() + 30 * 24 * 3600;
        let _ = self.db.prune_sessions();
        self.db.create_session(user_id, &id, &csrf, expires).ok()?;
        Some(cookie_header(
            "inkrun_session",
            &id,
            Some(30 * 24 * 3600),
            self.secure(req),
        ))
    }

    fn with_session_cookie(&self, resp: Response, cookie: Option<String>) -> Response {
        match cookie {
            Some(c) => resp.cookie(&c),
            None => Response::text(500, "The session could not be saved. Try again."),
        }
    }

    fn secure(&self, req: &Request) -> bool {
        self.config.secure_cookies || req.is_secure()
    }

    fn session(&self, req: &Request) -> Option<Session> {
        req.cookie("inkrun_session")
            .and_then(|sid| self.db.session(&sid).ok().flatten())
    }

    // ---- desk ---------------------------------------------------------------

    fn admin_guard(&self, page: &Page<'_>) -> bool {
        page.user.is_some_and(|u| u.role == "admin")
    }

    fn admin_redirect(&self) -> Response {
        Response::redirect("/admin/login")
    }

    fn admin_home(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let posts = self.db.count_published().unwrap_or(0);
        let drafts = self.db.count_drafts().unwrap_or(0);
        let comments = self.db.count_comments().unwrap_or(0);
        let media = self.db.count_media().unwrap_or(0);
        let latest = self.db.list_all_posts(6).unwrap_or_default();
        let msg = match req.param("saved") {
            Some(_) => "Saved.",
            None => "",
        };
        html_response(views::admin_dashboard(
            page, posts, drafts, comments, media, &latest, msg,
        ))
    }

    fn admin_login_page(&self, _req: &Request, page: &Page<'_>, error: &str) -> Response {
        if self.admin_guard(page) {
            return Response::redirect("/admin");
        }
        html_response(views::admin_login_page(page, error))
    }

    fn admin_login(&self, req: &Request, page: &Page<'_>) -> Response {
        if !same_origin(req) {
            return Response::text(403, "Cross-site form submissions are not accepted.");
        }
        let form = req.form();
        let password = form
            .fields
            .get("password")
            .map(|s| s.as_str())
            .unwrap_or("");
        let ip = client_ip(req, self.config.trust_proxy);
        if !self
            .limiter
            .allow(&format!("admin-login:{ip}"), 6, Duration::from_secs(60))
        {
            return html_response(views::admin_login_page(
                page,
                "Too many attempts. Wait a minute.",
            ));
        }
        if password.len() > 200 {
            return html_response(views::admin_login_page(
                page,
                "That password does not open the desk.",
            ));
        }
        let admin = self.db.admin_user().ok().flatten();
        match admin {
            Some(u) if verify_password(password, &u.password_hash) => {
                let cookie = self.start_session(req, u.id);
                self.with_session_cookie(Response::redirect("/admin"), cookie)
            }
            Some(_) => html_response(views::admin_login_page(
                page,
                "That password does not open the desk.",
            )),
            None => {
                let _ = hash_password(password);
                html_response(views::admin_login_page(
                    page,
                    "That password does not open the desk.",
                ))
            }
        }
    }

    fn admin_posts(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let posts = self.db.list_all_posts(200).unwrap_or_default();
        let msg = match req.param("saved") {
            Some(_) => "Saved.",
            None => "",
        };
        html_response(views::admin_posts_page(page, &posts, msg))
    }

    fn admin_editor(&self, _req: &Request, page: &Page<'_>, id: Option<i64>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let post = id.and_then(|id| self.db.post_by_id(id).ok().flatten());
        if id.is_some() && post.is_none() {
            return self.admin_not_found(page);
        }
        let tags = post
            .as_ref()
            .map(|p| self.db.tags_for_post(p.id).unwrap_or_default().join(", "))
            .unwrap_or_default();
        html_response(views::admin_editor_page(page, post.as_ref(), &tags, "", ""))
    }

    fn admin_save(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        let get = |k: &str| {
            form.fields
                .get(k)
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let title = get("title");
        let body = form.fields.get("body").cloned().unwrap_or_default();
        if title.is_empty() || title.chars().count() > 200 || body.trim().is_empty() {
            let id = parse_id(&get("id"));
            let existing = id.and_then(|id| self.db.post_by_id(id).ok().flatten());
            let t = now();
            let draft = Post {
                id: existing.as_ref().map(|p| p.id).unwrap_or(0),
                slug: get("slug"),
                title,
                dek: get("dek"),
                body,
                section: get("section"),
                status: get("status"),
                created_at: existing.as_ref().map(|p| p.created_at).unwrap_or(t),
                updated_at: t,
                published_at: existing.as_ref().and_then(|p| p.published_at),
                comments: existing.as_ref().map(|p| p.comments).unwrap_or(0),
            };
            let tags = get("tags");
            return html_response(views::admin_editor_page(
                page,
                Some(&draft),
                &tags,
                "The headline and the story cannot be empty.",
                "",
            ));
        }
        let slug = {
            let s = slugify(&get("slug"));
            if s.is_empty() { slugify(&title) } else { s }
        };
        let dek = get("dek");
        let section = get("section");
        let status = if get("status") == "published" {
            "published"
        } else {
            "draft"
        };
        let mut tags: Vec<String> = get("tags")
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .take(8)
            .collect();
        // The section is a heading readers can click: keep it a real tag.
        let section_is_tag = !section.is_empty()
            && section.chars().count() <= 40
            && !section
                .chars()
                .any(|c| c.is_control() || c == '/' || c == '\\');
        if section_is_tag
            && tags.len() < 8
            && !tags.iter().any(|t| t.eq_ignore_ascii_case(&section))
        {
            tags.push(section.clone());
        }
        let id = parse_id(&get("id"));
        let fields = PostFields {
            title: &title,
            slug: &slug,
            dek: &dek,
            body: &body,
            section: &section,
            status,
        };
        let result = match id {
            Some(id) => self.db.update_post(id, &fields).map(|_| id),
            None => self.db.create_post(&fields),
        };
        match result {
            Ok(id) => match self.db.set_tags(id, &tags) {
                Ok(()) => Response::redirect("/admin/posts?saved=1"),
                Err(_) => Response::text(
                    500,
                    "The story was saved but its tags were not. Edit it and save again.",
                ),
            },
            Err(_) => Response::text(500, "The story could not be saved."),
        }
    }

    fn admin_delete_post(&self, req: &Request, page: &Page<'_>, id: Option<i64>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        if let Some(id) = id {
            if self.db.delete_post(id).is_err() {
                return Response::text(500, "The story could not be deleted.");
            }
        }
        Response::redirect("/admin/posts")
    }

    fn admin_preview(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return Response::text(403, "Forbidden");
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        let body = form.fields.get("body").cloned().unwrap_or_default();
        let title = form.fields.get("title").cloned().unwrap_or_default();
        Response::from_bytes(
            200,
            "text/html; charset=utf-8",
            md::render_article(&body, &title).into_bytes(),
        )
    }

    fn admin_media(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let media = self.db.list_media().unwrap_or_default();
        let msg = match req.param("uploaded") {
            Some(_) => "Uploaded.",
            None => "",
        };
        html_response(views::admin_media_page(page, &media, msg, ""))
    }

    fn admin_upload(&self, req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        let media = self.db.list_media().unwrap_or_default();
        let Some(file) = form.files.into_iter().find(|f| f.field == "file") else {
            return html_response(views::admin_media_page(
                page,
                &media,
                "",
                "No file arrived.",
            ));
        };
        if file.data.len() > 8 * 1024 * 1024 {
            return html_response(views::admin_media_page(
                page,
                &media,
                "",
                "That picture is over 8 MB.",
            ));
        }
        let Some((ext, mime)) = sniff_image(&file.data) else {
            return html_response(views::admin_media_page(
                page,
                &media,
                "",
                "Only PNG, JPEG, GIF, WebP or AVIF pictures are accepted.",
            ));
        };
        let filename = format!("{}.{ext}", random_hex(8));
        let path = self.media_dir.join(&filename);
        if std::fs::write(&path, &file.data).is_err() {
            return html_response(views::admin_media_page(
                page,
                &media,
                "",
                "The file could not be written.",
            ));
        }
        let original = sanitize_name(&file.filename);
        if self
            .db
            .add_media(&filename, &original, mime, file.data.len() as i64)
            .is_err()
        {
            let _ = std::fs::remove_file(&path);
            return html_response(views::admin_media_page(
                page,
                &media,
                "",
                "The file could not be recorded.",
            ));
        }
        Response::redirect("/admin/media?uploaded=1")
    }

    fn admin_delete_media(&self, req: &Request, page: &Page<'_>, id: Option<i64>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        if let Some(id) = id {
            if let Ok(Some(m)) = self.db.delete_media(id) {
                let _ = std::fs::remove_file(self.media_dir.join(&m.filename));
                if self.db.setting("portrait").ok().flatten().as_deref()
                    == Some(m.filename.as_str())
                {
                    let _ = self.db.set_setting("portrait", "");
                }
            }
        }
        Response::redirect("/admin/media")
    }

    fn admin_set_portrait(&self, req: &Request, page: &Page<'_>, id: Option<i64>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        if let Some(id) = id {
            if let Ok(Some(m)) = self.db.media_by_id(id) {
                let _ = self.db.set_setting("portrait", &m.filename);
            }
        }
        Response::redirect("/admin/media")
    }

    fn admin_comments(&self, _req: &Request, page: &Page<'_>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let comments = self.db.all_comments(200).unwrap_or_default();
        html_response(views::admin_comments_page(page, &comments, ""))
    }

    fn admin_delete_comment(&self, req: &Request, page: &Page<'_>, id: Option<i64>) -> Response {
        if !self.admin_guard(page) {
            return self.admin_redirect();
        }
        let form = req.form();
        if !csrf_ok(page, &form) {
            return Response::text(403, "Forbidden");
        }
        if let Some(id) = id {
            let _ = self.db.delete_comment(id);
        }
        Response::redirect("/admin/comments")
    }

    fn admin_not_found(&self, page: &Page<'_>) -> Response {
        let mut r = html_response(page.admin_layout(
            "Not found",
            "/admin/posts",
            r#"<div class="admin-head"><h1>That story is not on file.</h1><a class="link" href="/admin/posts">Back to posts</a></div>"#,
            "",
        ));
        r.status = 404;
        r
    }

    // ---- assets and media ---------------------------------------------------

    fn static_asset(&self, req: &Request, segs: &[&str]) -> Response {
        let name = segs.join("/");
        let Some((mime, bytes)) = static_asset(&name) else {
            return Response::text(404, "Not found");
        };
        let etag = format!(
            "\"inkrun-{}-{}\"",
            env!("CARGO_PKG_VERSION"),
            name.replace('/', "-")
        );
        let cache = if name.starts_with("fonts/") {
            "public, max-age=86400"
        } else {
            "public, max-age=300"
        };
        let fresh = req
            .header("if-none-match")
            .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"));
        if fresh {
            return Response::empty(304).with_header("ETag", &etag).cache(cache);
        }
        Response::from_static(200, mime, bytes)
            .with_header("ETag", &etag)
            .cache(cache)
    }

    fn media_file(&self, req: &Request, file: &str) -> Response {
        if !valid_media_name(file) {
            return Response::text(404, "Not found");
        }
        let Some(m) = self.db.media_by_filename(file).ok().flatten() else {
            return Response::text(404, "Not found");
        };
        let etag = format!("\"media-{}\"", m.filename);
        let cache = "public, max-age=31536000, immutable";
        if req
            .header("if-none-match")
            .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"))
        {
            return Response::empty(304).with_header("ETag", &etag).cache(cache);
        }
        match std::fs::File::open(self.media_dir.join(&m.filename)) {
            Ok(file) => {
                let len = file.metadata().map(|md| md.len()).unwrap_or(0);
                Response::from_file(200, &m.mime, file, len)
                    .with_header("ETag", &etag)
                    .cache(cache)
            }
            Err(_) => Response::text(404, "Not found"),
        }
    }

    fn rss(&self, req: &Request) -> Response {
        let base = self
            .config
            .base_url
            .clone()
            .unwrap_or_else(|| req.base_url());
        let posts = self.db.list_published_full(30, 0).unwrap_or_default();
        let mut items = String::new();
        for p in &posts {
            items.push_str(&format!(
                "<item><title>{}</title><link>{}/post/{}</link><guid isPermaLink=\"true\">{}/post/{}</guid><pubDate>{}</pubDate><description>{}</description></item>",
                xml_escape(&p.title),
                xml_escape(&base),
                url_encode(&p.slug),
                xml_escape(&base),
                url_encode(&p.slug),
                format_rfc2822(p.public_date()),
                xml_escape(&plain_excerpt(&p.body, 300)),
            ));
        }
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\"><channel><title>{}</title><link>{}/</link><description>{}</description><language>en</language><lastBuildDate>{}</lastBuildDate><atom:link href=\"{}/rss.xml\" rel=\"self\" type=\"application/rss+xml\"/>{}</channel></rss>",
            xml_escape(self.site_name()),
            xml_escape(&base),
            xml_escape(&self.config.tagline),
            format_rfc2822(now()),
            xml_escape(&base),
            items
        );
        Response::from_bytes(200, "application/rss+xml; charset=utf-8", xml.into_bytes())
            .cache("public, max-age=60")
    }
}

fn html_response(html: String) -> Response {
    Response::html(html).cache("no-store")
}

/// Escape for XML and drop the code points XML 1.0 cannot carry at all.
fn xml_escape(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r') || (*c >= ' ' && *c != '\u{FFFE}' && *c != '\u{FFFF}')
        })
        .collect();
    esc(&cleaned)
}

fn parse_id(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok().filter(|id| *id > 0)
}

fn csrf_ok(page: &Page<'_>, form: &FormData) -> bool {
    let expected = page.csrf.unwrap_or("");
    let given = form.fields.get("_csrf").map(|s| s.as_str()).unwrap_or("");
    !expected.is_empty() && constant_time_eq(expected.as_bytes(), given.as_bytes())
}

fn client_ip(req: &Request, trust_proxy: bool) -> String {
    if trust_proxy && req.peer.ip().is_loopback() {
        // Behind a local tunnel: Cloudflare's own header first, then the
        // rightmost hop a proxy appended. The leftmost value is the client's
        // own claim and would let anyone rotate a rate limit.
        if let Some(ip) = req.header("cf-connecting-ip") {
            let ip = ip.trim();
            if !ip.is_empty() && ip.len() < 64 {
                return ip.to_string();
            }
        }
        if let Some(xff) = req.header("x-forwarded-for") {
            if let Some(last) = xff.split(',').next_back() {
                let last = last.trim();
                if !last.is_empty() && last.len() < 64 {
                    return last.to_string();
                }
            }
        }
    }
    req.peer.ip().to_string()
}

/// Reject a form post that a browser says came from another site.
fn same_origin(req: &Request) -> bool {
    if let Some(site) = req.header("sec-fetch-site") {
        if site.eq_ignore_ascii_case("cross-site") {
            return false;
        }
    }
    if let Some(origin) = req.header("origin") {
        let host = req.host();
        return origin.ends_with(&host);
    }
    true
}

/// A redirect target that stays on this site.
fn safe_next(next: &str) -> &str {
    let ok = next.starts_with('/')
        && !next.starts_with("//")
        && !next.starts_with("/\\")
        && !next.chars().any(|c| c.is_control() || c == '\\');
    if ok { next } else { "/" }
}

fn sniff_image(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some(("png", "image/png"));
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("jpg", "image/jpeg"));
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some(("gif", "image/gif"));
    }
    if data.len() > 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    if data.len() > 12
        && &data[4..8] == b"ftyp"
        && (&data[8..12] == b"avif" || &data[8..12] == b"avis")
    {
        return Some(("avif", "image/avif"));
    }
    None
}

fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\'')
        .take(120)
        .collect();
    if clean.trim().is_empty() {
        "upload".to_string()
    } else {
        clean.trim().to_string()
    }
}

fn valid_media_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

struct RateLimiter {
    inner: Mutex<HashMap<String, Vec<Instant>>>,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
}

impl RateLimiter {
    fn allow(&self, key: &str, max: usize, window: Duration) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 4096 {
            map.retain(|_, hits| hits.iter().any(|t| t.elapsed() < window));
            if map.len() > 4096 {
                map.clear();
            }
        }
        let hits = map.entry(key.to_string()).or_default();
        hits.retain(|t| t.elapsed() < window);
        if hits.len() >= max {
            false
        } else {
            hits.push(Instant::now());
            true
        }
    }
}

const STYLE_CSS: &str = include_str!("../static/style.css");
const APP_JS: &str = include_str!("../static/app.js");
const FAVICON: &str = include_str!("../static/favicon.svg");
const FONT_ZILLA_700: &[u8] = include_bytes!("../static/fonts/zilla-slab-700.woff2");
const FONT_SPECTRAL_400: &[u8] = include_bytes!("../static/fonts/spectral-400.woff2");
const FONT_SPECTRAL_500: &[u8] = include_bytes!("../static/fonts/spectral-500.woff2");
const FONT_SPECTRAL_400I: &[u8] = include_bytes!("../static/fonts/spectral-400-italic.woff2");
const FONT_OFL: &str = include_str!("../static/fonts/OFL.txt");

fn static_asset(name: &str) -> Option<(&'static str, &'static [u8])> {
    match name {
        "style.css" => Some(("text/css; charset=utf-8", STYLE_CSS.as_bytes())),
        "app.js" => Some(("text/javascript; charset=utf-8", APP_JS.as_bytes())),
        "favicon.svg" => Some(("image/svg+xml", FAVICON.as_bytes())),
        "fonts/zilla-slab-700.woff2" => Some(("font/woff2", FONT_ZILLA_700)),
        "fonts/spectral-400.woff2" => Some(("font/woff2", FONT_SPECTRAL_400)),
        "fonts/spectral-500.woff2" => Some(("font/woff2", FONT_SPECTRAL_500)),
        "fonts/spectral-400-italic.woff2" => Some(("font/woff2", FONT_SPECTRAL_400I)),
        "fonts/OFL.txt" => Some(("text/plain; charset=utf-8", FONT_OFL.as_bytes())),
        _ => None,
    }
}
