//! HTML views. Every dynamic value goes through `esc` unless it is markup the
//! renderer produced itself.

use crate::db::{Comment, CommentWithPost, Media, Post, User};
use crate::md;
use crate::util::{
    format_date, format_date_long, html_escape as esc, now, plain_excerpt, url_encode, year_of,
};

pub struct Page<'a> {
    pub site: &'a str,
    pub tagline: &'a str,
    pub base_url: &'a str,
    pub path: &'a str,
    pub user: Option<&'a User>,
    pub csrf: Option<&'a str>,
}

impl<'a> Page<'a> {
    fn is_admin(&self) -> bool {
        self.user.is_some_and(|u| u.role == "admin")
    }

    fn year(&self) -> i64 {
        year_of(now())
    }

    fn active(&self, href: &str) -> &'static str {
        if href == "/" {
            if self.path == "/" { "is-active" } else { "" }
        } else if self.path == href || self.path.starts_with(&format!("{href}/")) {
            "is-active"
        } else {
            ""
        }
    }

    fn current(&self, href: &str) -> &'static str {
        if self.active(href) == "is-active" {
            "aria-current=\"page\""
        } else {
            ""
        }
    }

    fn canonical(&self) -> String {
        let encoded: Vec<String> = self.path.split('/').map(url_encode).collect();
        format!("{}{}", self.base_url, encoded.join("/"))
    }

    pub fn layout(&self, title: &str, description: &str, body: &str) -> String {
        format!(
            r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} | {site}</title>
<meta name="description" content="{desc}">
<link rel="canonical" href="{canonical}">
<link rel="preload" href="/static/fonts/zilla-slab-700.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="/static/fonts/spectral-400.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="/static/fonts/spectral-400-italic.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/static/style.css">
<link rel="alternate" type="application/rss+xml" title="{site}" href="/rss.xml">
<link rel="icon" href="/static/favicon.svg" type="image/svg+xml">
<script src="/static/app.js" defer></script>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header class="masthead">
  <div class="slab">
    <div class="container slab__inner">
      <span class="slab__date">{date}</span>
      <span class="slab__sep" aria-hidden="true"></span>
      <span class="slab__who">Edited by Vaibhav</span>
      <span class="slab__links">
        <a href="/rss.xml">RSS</a>
        <a href="/admin">{admin}</a>
      </span>
    </div>
  </div>
  <div class="container nameplate">
    <a class="wordmark" href="/" aria-label="{site}, front page">{site}</a>
    <p class="tagline">{tagline}</p>
  </div>
  <nav class="container sections" aria-label="Primary">
    <a class="{a_latest}" {c_latest} href="/">Latest</a>
    <a class="{a_archive}" {c_archive} href="/archive">Archive</a>
    <a class="{a_tags}" {c_tags} href="/tags">Sections</a>
    <a class="{a_search}" {c_search} href="/search">Search</a>
    <a class="{a_about}" {c_about} href="/about">About</a>
  </nav>
</header>
<main id="main">
{body}
</main>
<footer class="colophon">
  <div class="container colophon__inner">
    <div class="colophon__top">
      <a class="wordmark wordmark--small" href="/">{site}</a>
      <p class="colophon__line">{tagline} Written and edited by Vaibhav, and printed from a small Rust binary.</p>
    </div>
    <nav class="colophon__links" aria-label="Site">
      <a href="https://github.com/thisisforlearn" rel="me">GitHub</a>
      <a href="https://huggingface.co/neko-i-am-a-cat" rel="me">Hugging Face</a>
      <a href="https://gitlab.com/neko-meow" rel="me">GitLab</a>
      <a href="mailto:nekomeowpurr@proton.me">nekomeowpurr@proton.me</a>
      <a href="mailto:nekosite@proton.me">nekosite@proton.me</a>
      <a href="/rss.xml">RSS</a>
      <a href="/archive">Archive</a>
      <a href="/about">About</a>
    </nav>
    <p class="colophon__legal">© {year} Vaibhav. Published under the GNU General Public License, version 3 or later. Set in Zilla Slab and Spectral; built in Rust with SQLite.</p>
  </div>
</footer>
</body>
</html>"##,
            title = esc(title),
            site = esc(self.site),
            desc = esc(description),
            canonical = esc(&self.canonical()),
            date = esc(&format_date_long(now())),
            admin = if self.is_admin() { "Desk" } else { "Admin" },
            tagline = esc(self.tagline),
            a_latest = self.active("/"),
            c_latest = self.current("/"),
            a_archive = self.active("/archive"),
            c_archive = self.current("/archive"),
            a_tags = self.active("/tags"),
            c_tags = self.current("/tags"),
            a_search = self.active("/search"),
            c_search = self.current("/search"),
            a_about = self.active("/about"),
            c_about = self.current("/about"),
            body = body,
            year = self.year(),
        )
    }

    pub fn admin_layout(&self, title: &str, active: &str, body: &str, notice: &str) -> String {
        let nav_item = |href: &str, label: &str| {
            let cls = if active == href { "is-active" } else { "" };
            format!(r#"<a class="{cls}" href="{href}">{label}</a>"#)
        };
        let csrf = self.csrf.unwrap_or("");
        let body = format!(
            r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} | {site} desk</title>
<meta name="description" content="The writing desk of {site}">
<link rel="stylesheet" href="/static/style.css">
<link rel="icon" href="/static/favicon.svg" type="image/svg+xml">
<script src="/static/app.js" defer></script>
</head>
<body class="admin-body">
<header class="admin-bar">
  <div class="container admin-bar__inner">
    <a class="admin-bar__brand" href="/admin">{site} <span>desk</span></a>
    <nav class="admin-nav" aria-label="Desk">
      {nav_posts}
      {nav_media}
      {nav_comments}
      {nav_account}
      <a href="/">View site</a>
    </nav>
    <form class="admin-out" method="post" action="/admin/logout">
      <input type="hidden" name="_csrf" value="{csrf}">
      <button class="btn btn--quiet btn--small" type="submit">Log out</button>
    </form>
  </div>
</header>
<main class="container admin-main">
{notice}
{body}
</main>
</body>
</html>"#,
            title = esc(title),
            site = esc(self.site),
            nav_posts = nav_item("/admin/posts", "Posts"),
            nav_media = nav_item("/admin/media", "Media"),
            nav_comments = nav_item("/admin/comments", "Comments"),
            nav_account = nav_item("/account", "Account"),
        );
        body
    }
}

fn notice(message: &str, kind: &str) -> String {
    if message.is_empty() {
        return String::new();
    }
    let role = if kind == "error" { "alert" } else { "status" };
    format!(
        r#"<p class="notice notice--{kind}" role="{role}">{}</p>"#,
        esc(message)
    )
}

pub fn front_page(
    page: &Page<'_>,
    lead: Option<&Post>,
    recent: &[Post],
    tags: &[(String, i64)],
    letters: &[CommentWithPost],
) -> String {
    let mut body = String::with_capacity(16 * 1024);
    match lead {
        None => {
            body.push_str(
                r#"<section class="lead-story lead-story--empty">
  <div class="container">
    <p class="lead-story__standfirst">The first issue is at the press.</p>
    <h1 class="lead-story__head">A newspaper for one voice, set in Rust.</h1>
    <p class="lead-story__dek">Nothing has been published yet. The front page fills itself as stories are set.</p>
    <a class="btn btn--primary" href="/admin">Write the first story</a>
  </div>
</section>"#,
            );
        }
        Some(lead) => {
            let standfirst = if lead.dek.trim().is_empty() {
                plain_excerpt(&lead.body, 140)
            } else {
                lead.dek.clone()
            };
            body.push_str(&format!(
                r#"<section class="lead-story">
  <div class="container lead-story__inner">
    <p class="lead-story__standfirst">{standfirst}</p>
    <h1 class="lead-story__head"><a href="{href}">{title}</a></h1>
    <p class="lead-story__action"><a class="btn btn--primary" href="{href}">Read the story</a></p>
  </div>
</section>"#,
                standfirst = esc(&standfirst),
                href = post_href(lead),
                title = esc(&lead.title),
            ));
            let statement = first_sentence(&lead.body);
            if !statement.is_empty() {
                body.push_str(&format!(
                    r#"<section class="front-opening">
  <div class="container">
    <p class="front-opening__statement">{statement}</p>
  </div>
</section>"#,
                    statement = esc(&statement),
                ));
            }
        }
    }

    if !recent.is_empty() {
        let rows: String = recent.iter().take(5).map(post_row).collect();
        body.push_str(&format!(
            r#"<section class="front-block">
  <div class="container">
    <div class="front-block__head">
      <h2>More from this issue</h2>
      <a class="link" href="/archive">The archive</a>
    </div>
    <div class="rows">{rows}</div>
  </div>
</section>"#
        ));
    }

    if !tags.is_empty() {
        let items: String = tags
            .iter()
            .take(12)
            .map(|(name, count)| {
                format!(
                    r#"<a href="/tags/{slug}"><span>{name}</span><span class="num">{count}</span></a>"#,
                    slug = url_encode(name),
                    name = esc(name),
                    count = count
                )
            })
            .collect();
        body.push_str(&format!(
            r#"<section class="front-block front-block--rule">
  <div class="container front-tags">
    <h2>Sections</h2>
    <div class="tag-index">{items}</div>
  </div>
</section>"#
        ));
    }

    if !letters.is_empty() {
        let notes: String = letters
            .iter()
            .take(3)
            .map(|c| {
                format!(
                    r#"<li class="letter">
  <p class="letter__who">{who} <span class="letter__on">on</span> <a href="/post/{slug}">{title}</a></p>
  <p class="letter__body">{body}</p>
</li>"#,
                    who = esc(&c.author),
                    slug = url_encode(&c.post_slug),
                    title = esc(&c.post_title),
                    body = esc(&truncate(&c.body, 120)),
                )
            })
            .collect();
        body.push_str(&format!(
            r#"<section class="front-block front-block--rule">
  <div class="container front-letters">
    <div class="front-block__head"><h2>Letters</h2><span class="muted">Notes from readers</span></div>
    <ol class="letters">{notes}</ol>
  </div>
</section>"#
        ));
    }

    body.push_str(&format!(
        r#"<section class="front-block front-block--rule">
  <div class="container about-split">
    <div class="about-split__text">
      <h2>The editor</h2>
      <p class="lead">{tagline}</p>
      <p>inkrun is a personal newspaper: long thoughts, short notes, and the occasional correction. It is set and served from one small Rust binary.</p>
      <p><a class="link" href="/about">About the editor and the colophon</a></p>
    </div>
    <div class="about-split__seal">{seal}</div>
  </div>
</section>"#,
        tagline = esc(page.tagline),
        seal = monogram("V", "seal"),
    ));

    page.layout("Latest", page.tagline, &body)
}

pub fn article_page(
    page: &Page<'_>,
    post: &Post,
    comments: &[Comment],
    notice_msg: &str,
    notice_kind: &str,
) -> String {
    let body_html = md::render_article(&post.body, &post.title);
    let notes = if comments.is_empty() {
        r#"<p class="muted notes__empty">No notes yet. The margin is open.</p>"#.to_string()
    } else {
        let items: String = comments
            .iter()
            .map(|c| {
                format!(
                    r#"<li class="note" id="note-{id}">
  <div class="note__head">
    {mono}
    <span class="note__who">{who}</span>
    <time datetime="{iso}">{date}</time>
  </div>
  <p class="note__body">{body}</p>
</li>"#,
                    id = c.id,
                    mono = monogram(&c.author, "monogram monogram--note"),
                    who = esc(&c.author),
                    iso = iso_date(c.created_at),
                    date = esc(&format_date(c.created_at)),
                    body = esc(&c.body),
                )
            })
            .collect();
        format!(r#"<ol class="notes">{items}</ol>"#)
    };

    let comment_form = match page.user {
        Some(u) => format!(
            r#"<form class="note-form" method="post" action="/post/{slug}/comments">
  <p class="note-form__who">Commenting as <strong>{name}</strong>. <a class="link" href="/account">Account</a></p>
  <div class="field">
    <label for="comment-body">Your note</label>
    <textarea class="textarea" id="comment-body" name="body" rows="5" maxlength="4000" required placeholder="What did this story leave with you?"></textarea>
  </div>
  <div class="honeypot" aria-hidden="true"><label for="website">Website</label><input id="website" name="website" tabindex="-1" autocomplete="off"></div>
  <button class="btn btn--primary" type="submit">Post the note</button>
</form>"#,
            slug = url_encode(&post.slug),
            name = esc(&u.name),
        ),
        None => format!(
            r#"<form class="note-form" method="post" action="/post/{slug}/comments">
  <div class="field">
    <label for="comment-author">Your name</label>
    <input class="input" id="comment-author" name="author" maxlength="60" required autocomplete="nickname">
  </div>
  <div class="field">
    <label for="comment-body">Your note</label>
    <textarea class="textarea" id="comment-body" name="body" rows="5" maxlength="4000" required placeholder="What did this story leave with you?"></textarea>
  </div>
  <div class="honeypot" aria-hidden="true"><label for="website">Website</label><input id="website" name="website" tabindex="-1" autocomplete="off"></div>
  <button class="btn btn--primary" type="submit">Post the note</button>
  <p class="note-form__help">Anyone may write here. <a class="link" href="/register">Make an account</a> to keep your name, or <a class="link" href="/login">sign in</a>.</p>
</form>"#,
            slug = url_encode(&post.slug),
        ),
    };

    let body = format!(
        r#"<article class="article">
  <header class="container article__head">
    <p class="article__meta">{section}<time datetime="{iso}">{date}</time></p>
    <h1 class="article__title">{title}</h1>
    {dek}
    <p class="byline">By Vaibhav</p>
  </header>
  <div class="container article__grid">
    <div class="prose">{body_html}</div>
    <aside class="marginalia" id="notes">
      <h2 class="marginalia__title">Notes</h2>
      <p class="marginalia__intro">Readers write in the margin. The paper keeps every note.</p>
      {notice}
      {notes}
      {form}
    </aside>
  </div>
</article>"#,
        section = if post.section.is_empty() {
            String::new()
        } else if post.section.chars().count() > 40
            || post
                .section
                .chars()
                .any(|c| c.is_control() || c == '/' || c == '\\')
        {
            format!(
                r#"<span>{}</span><span class="article__sep" aria-hidden="true"></span>"#,
                esc(&post.section)
            )
        } else {
            format!(
                r#"<a href="/tags/{}">{}</a><span class="article__sep" aria-hidden="true"></span>"#,
                url_encode(&post.section),
                esc(&post.section)
            )
        },
        iso = iso_date(post.public_date()),
        date = esc(&format_date_long(post.public_date())),
        title = esc(&post.title),
        dek = if post.dek.is_empty() {
            String::new()
        } else {
            format!(r#"<p class="article__dek">{}</p>"#, esc(&post.dek))
        },
        body_html = body_html,
        notice = notice(notice_msg, notice_kind),
        notes = notes,
        form = comment_form,
    );
    page.layout(&post.title, &plain_excerpt(&post.body, 150), &body)
}

pub fn archive_page(page: &Page<'_>, posts: &[Post]) -> String {
    let mut rows = String::new();
    let mut year = 0;
    for p in posts {
        let y = year_of(p.public_date());
        if y != year {
            year = y;
            rows.push_str(&format!(r#"<h2 class="archive-year">{y}</h2>"#));
        }
        rows.push_str(&format!(
            r#"<article class="archive-row">
  <time datetime="{iso}">{date}</time>
  <h3 class="archive-row__title"><a href="{href}">{title}</a></h3>
  <span class="archive-row__section">{section}</span>
  <span class="archive-row__notes num">{notes}</span>
</article>"#,
            iso = iso_date(p.public_date()),
            date = esc(&format_date(p.public_date())),
            href = post_href(p),
            title = esc(&p.title),
            section = esc(&p.section),
            notes = p.comments,
        ));
    }
    if rows.is_empty() {
        rows.push_str(
            r#"<p class="muted">The archive is empty. The first issue is still at the press.</p>"#,
        );
    }
    let body = format!(
        r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>The archive</h1><p class="lead">Every story the paper has printed, newest first.</p></header>
    <div class="archive-list">{rows}</div>
  </div>
</section>"#
    );
    page.layout(
        "Archive",
        "Every story printed by inkrun, newest first.",
        &body,
    )
}

pub fn tags_page(page: &Page<'_>, tags: &[(String, i64)]) -> String {
    let rows: String = if tags.is_empty() {
        r#"<p class="muted">No sections yet. Sections appear when stories are tagged.</p>"#
            .to_string()
    } else {
        tags.iter()
            .map(|(name, count)| {
                format!(
                    r#"<a class="tag-row" href="/tags/{slug}"><span class="tag-row__name">{name}</span><span class="tag-row__count num">{count}</span></a>"#,
                    slug = url_encode(name),
                    name = esc(name),
                    count = count
                )
            })
            .collect()
    };
    let body = format!(
        r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>Sections</h1><p class="lead">The paper's standing desks, and how much each has printed.</p></header>
    <div class="tag-list">{rows}</div>
  </div>
</section>"#
    );
    page.layout("Sections", "Every section of the paper.", &body)
}

pub fn tag_page(page: &Page<'_>, tag: &str, posts: &[Post]) -> String {
    let rows: String = posts.iter().map(post_row).collect();
    let body = format!(
        r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>{tag}</h1><p class="lead">Everything filed under this section.</p></header>
    <h2 class="visually-hidden">Stories</h2>
    <div class="rows">{rows}</div>
  </div>
</section>"#,
        tag = esc(tag)
    );
    page.layout(tag, &format!("Stories filed under {tag}."), &body)
}

pub fn search_page(page: &Page<'_>, q: &str, posts: &[Post]) -> String {
    let rows: String = posts.iter().map(post_row).collect();
    let results = if q.is_empty() {
        r#"<p class="muted">Type a word and the paper will look through every story.</p>"#
            .to_string()
    } else if posts.is_empty() {
        format!(
            r#"<p class="muted">Nothing in the archive matches “{}”.</p>"#,
            esc(q)
        )
    } else {
        format!(
            r#"<p class="muted num">{count} found.</p><h2 class="visually-hidden">Results</h2><div class="rows">{rows}</div>"#,
            count = posts.len()
        )
    };
    let body = format!(
        r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>Search</h1><p class="lead">Look through the paper's own words.</p></header>
    <form class="search-form" method="get" action="/search">
      <label class="field field--search"><span class="label">Search the paper</span><input class="input" type="search" name="q" value="{q}" autocomplete="off"></label>
      <button class="btn btn--primary" type="submit">Search</button>
    </form>
    <div class="search-results">{results}</div>
  </div>
</section>"#,
        q = esc(q)
    );
    page.layout("Search", "Search every story in the paper.", &body)
}

pub fn about_page(page: &Page<'_>, portrait: Option<&Media>) -> String {
    let portrait_html = match portrait {
        Some(m) => format!(
            r#"<img class="portrait" src="/media/{file}" alt="Portrait of Vaibhav" width="320" height="320">"#,
            file = esc(&m.filename)
        ),
        None => monogram("V", "seal seal--large"),
    };
    let body = format!(
        r#"<section class="page-block about">
  <div class="container">
    <header class="page-head page-head--about">
      <h1>A one-person paper, set from a phone.</h1>
      <p class="lead">inkrun is written and edited by Vaibhav. It runs on a small Rust binary and a SQLite file, on Termux or on a desk, and it prints long thoughts the way a paper does.</p>
    </header>
  </div>
</section>
<section class="about-body">
  <div class="container about__grid">
      <div class="about__portrait">{portrait}</div>
      <div class="about__text prose">
        <p>I write here when a thought needs more room than a message. The paper has sections, an archive, a feed, and a margin where readers can leave notes. Nothing is tracked; there is no script from anyone else on any page.</p>
        <p>The design is a broadsheet: Zilla Slab for the heads, Spectral for the text, hairlines between the columns, and one dried-brick signal for the things that are links. It is meant to read the same on a phone as on a desk, only narrower.</p>
        <h2>Find me</h2>
        <dl class="facts">
          <dt>Author</dt><dd>Vaibhav</dd>
          <dt>GitHub</dt><dd><a class="link" href="https://github.com/thisisforlearn" rel="me">github.com/thisisforlearn</a></dd>
          <dt>Hugging Face</dt><dd><a class="link" href="https://huggingface.co/neko-i-am-a-cat" rel="me">huggingface.co/neko-i-am-a-cat</a></dd>
          <dt>GitLab</dt><dd><a class="link" href="https://gitlab.com/neko-meow" rel="me">gitlab.com/neko-meow</a></dd>
          <dt>Email</dt><dd><a class="link" href="mailto:nekomeowpurr@proton.me">nekomeowpurr@proton.me</a> (primary)<br><a class="link" href="mailto:nekosite@proton.me">nekosite@proton.me</a> (backup)</dd>
        </dl>
        <h2>Colophon</h2>
        <p>Set in Zilla Slab and Spectral, both under the SIL Open Font License. Built with Rust and SQLite, with no web framework and no JavaScript library. The source is free software under the GNU General Public License, version 3 or later.</p>
        <p class="muted">The official home of the code is the GitHub repository of thisisforlearn, mirrored on GitLab, with releases also archived on request by email.</p>
      </div>
  </div>
</section>"#,
        portrait = portrait_html
    );
    page.layout(
        "About",
        "About inkrun, Vaibhav, and how the paper is made.",
        &body,
    )
}

pub fn reader_login_page(page: &Page<'_>, error: &str, next: &str, registered: bool) -> String {
    let body = format!(
        r#"<section class="auth">
  <div class="container">
    <header class="page-head"><h1>{title}</h1><p class="lead">{lead}</p></header>
    {error}
    <form class="form" method="post" action="/login">
      <input type="hidden" name="next" value="{next}">
      <div class="field"><label for="login-name">Name</label><input class="input" id="login-name" name="name" required autocomplete="username" maxlength="60"></div>
      <div class="field"><label for="login-pass">Password</label><input class="input" id="login-pass" name="password" type="password" required autocomplete="current-password"></div>
      <div class="form__actions"><button class="btn btn--primary" type="submit">Sign in</button><a class="link" href="/register">Make an account</a></div>
    </form>
  </div>
</section>"#,
        title = if registered {
            "The account is made."
        } else {
            "Sign in"
        },
        lead = if registered {
            "Sign in to comment under your own name."
        } else {
            "A name and a password are all it takes."
        },
        error = notice(error, "error"),
        next = esc(next),
    );
    page.layout("Sign in", "Sign in to inkrun.", &body)
}

pub fn reader_register_page(page: &Page<'_>, error: &str, name: &str) -> String {
    let body = format!(
        r#"<section class="auth">
  <div class="container">
    <header class="page-head"><h1>Make an account</h1><p class="lead">An account keeps your name on your notes. Comments stay open to everyone.</p></header>
    {error}
    <form class="form" method="post" action="/register">
      <div class="field"><label for="reg-name">Name</label><input class="input" id="reg-name" name="name" required autocomplete="username" maxlength="60" value="{name}"></div>
      <div class="field"><label for="reg-pass">Password</label><input class="input" id="reg-pass" name="password" type="password" required autocomplete="new-password" minlength="8"><p class="help">Eight characters or more. It is stored hashed, never in the clear.</p></div>
      <div class="form__actions"><button class="btn btn--primary" type="submit">Make the account</button><a class="link" href="/login">I already have one</a></div>
    </form>
  </div>
</section>"#,
        error = notice(error, "error"),
        name = esc(name),
    );
    page.layout(
        "Make an account",
        "Make an account to comment in inkrun.",
        &body,
    )
}

pub fn account_page(page: &Page<'_>, user: &User, notice_msg: &str, notice_kind: &str) -> String {
    let body = format!(
        r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>Your account</h1><p class="lead">Signed in as {name}.</p></header>
    {notice}
    <div class="account">
      <div class="account__who">{mono}<div><p class="account__name">{name}</p><p class="muted">{role} since {since}</p></div></div>
      <form class="form" method="post" action="/account/password">
        <input type="hidden" name="_csrf" value="{csrf}">
        <div class="field"><label for="old-pass">Current password</label><input class="input" id="old-pass" name="current" type="password" required autocomplete="current-password"></div>
        <div class="field"><label for="new-pass">New password</label><input class="input" id="new-pass" name="new" type="password" required autocomplete="new-password" minlength="8"></div>
        <div class="form__actions"><button class="btn btn--primary" type="submit">Change the password</button></div>
      </form>
      <form method="post" action="/logout"><input type="hidden" name="_csrf" value="{csrf}"><button class="btn btn--quiet" type="submit">Sign out</button></form>
    </div>
  </div>
</section>"#,
        name = esc(&user.name),
        role = if user.role == "admin" {
            "Editor"
        } else {
            "Reader"
        },
        since = esc(&format_date(user.created_at)),
        mono = monogram(&user.name, "monogram monogram--big"),
        csrf = esc(page.csrf.unwrap_or("")),
        notice = notice(notice_msg, notice_kind),
    );
    if user.role == "admin" {
        page.admin_layout("Account", "/account", &body, "")
    } else {
        page.layout("Your account", "Your inkrun account.", &body)
    }
}

// ---- desk (admin) -----------------------------------------------------------

pub fn admin_login_page(page: &Page<'_>, error: &str) -> String {
    let body = format!(
        r#"<section class="auth auth--desk">
  <div class="container">
    <header class="page-head"><h1>The desk</h1><p class="lead">The editor's door. Password changes are in the account page once you are in.</p></header>
    {error}
    <form class="form" method="post" action="/admin/login">
      <div class="field"><label for="desk-pass">Password</label><input class="input" id="desk-pass" name="password" type="password" required autocomplete="current-password" autofocus></div>
      <div class="form__actions"><button class="btn btn--primary" type="submit">Open the desk</button><a class="link" href="/">Back to the paper</a></div>
    </form>
  </div>
</section>"#,
        error = notice(error, "error"),
    );
    page.layout("The desk", "The editor's desk of inkrun.", &body)
}

pub fn admin_dashboard(
    page: &Page<'_>,
    posts: i64,
    drafts: i64,
    comments: i64,
    media: i64,
    latest: &[Post],
    notice_msg: &str,
) -> String {
    let rows: String = latest.iter().take(6).map(admin_post_row).collect();
    let empty = if latest.is_empty() {
        r#"<p class="muted">No stories yet. The first one starts with the button above.</p>"#
    } else {
        ""
    };
    let body = format!(
        r#"<div class="admin-head"><h1>The desk</h1><a class="btn btn--primary" href="/admin/posts/new">New story</a></div>
<div class="stats">
  <div class="stat"><span class="stat__num num">{posts}</span><span class="stat__label">published</span></div>
  <div class="stat"><span class="stat__num num">{drafts}</span><span class="stat__label">drafts</span></div>
  <div class="stat"><span class="stat__num num">{comments}</span><span class="stat__label">notes</span></div>
  <div class="stat"><span class="stat__num num">{media}</span><span class="stat__label">files</span></div>
</div>
<section class="admin-block">
  <div class="admin-block__head"><h2>Recently set</h2><a class="link" href="/admin/posts">All posts</a></div>
  {empty}
  <div class="table-wrap"><table class="table"><thead><tr><th scope="col">Story</th><th scope="col">State</th><th scope="col">Notes</th><th scope="col">Updated</th><th scope="col"><span class="visually-hidden">Actions</span></th></tr></thead><tbody>{rows}</tbody></table></div>
</section>"#,
        posts = posts,
        drafts = drafts,
        comments = comments,
        media = media,
        empty = empty,
    );
    page.admin_layout("Desk", "/admin", &body, &notice(notice_msg, "ok"))
}

pub fn admin_posts_page(page: &Page<'_>, posts: &[Post], notice_msg: &str) -> String {
    let rows: String = posts.iter().map(admin_post_row).collect();
    let empty = if posts.is_empty() {
        r#"<p class="muted">No stories yet. The first one starts with the button above.</p>"#
    } else {
        ""
    };
    let body = format!(
        r#"<div class="admin-head"><h1>Posts</h1><a class="btn btn--primary" href="/admin/posts/new">New story</a></div>
{empty}
<div class="table-wrap"><table class="table"><thead><tr><th scope="col">Story</th><th scope="col">State</th><th scope="col">Notes</th><th scope="col">Updated</th><th scope="col"><span class="visually-hidden">Actions</span></th></tr></thead><tbody>{rows}</tbody></table></div>"#,
        empty = empty,
    );
    page.admin_layout("Posts", "/admin/posts", &body, &notice(notice_msg, "ok"))
}

fn admin_post_row(p: &Post) -> String {
    format!(
        r#"<tr>
  <td class="table__main"><a href="/admin/posts/{id}/edit">{title}</a><span class="table__slug">/{slug}</span></td>
  <td><span class="status status--{status}">{state}</span></td>
  <td class="num">{notes}</td>
  <td class="table__date">{date}</td>
  <td class="table__act"><a class="link" href="/admin/posts/{id}/edit">Edit</a></td>
</tr>"#,
        id = p.id,
        title = esc(&p.title),
        slug = esc(&p.slug),
        status = if p.status == "published" {
            "published"
        } else {
            "draft"
        },
        state = if p.status == "published" {
            "Published"
        } else {
            "Draft"
        },
        notes = p.comments,
        date = esc(&format_date(p.updated_at)),
    )
}

pub fn admin_editor_page(
    page: &Page<'_>,
    post: Option<&Post>,
    tags: &str,
    error: &str,
    notice_msg: &str,
) -> String {
    let (id, title, slug, section, dek, body, status) = match post {
        Some(p) => (
            p.id.to_string(),
            esc(&p.title),
            esc(&p.slug),
            esc(&p.section),
            esc(&p.dek),
            esc(&p.body),
            p.status.clone(),
        ),
        None => (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            "draft".into(),
        ),
    };
    let heading = if post.is_some_and(|p| p.id > 0) {
        "Edit story"
    } else {
        "New story"
    };
    let (delete, delete_form) = match post {
        Some(p) if p.id > 0 => (
            r#"<button class="btn btn--danger" type="submit" form="delete-post" data-confirm="Delete this story and every note under it?">Delete</button>"#.to_string(),
            format!(
                r#"<form id="delete-post" method="post" action="/admin/posts/{id}/delete"><input type="hidden" name="_csrf" value="{csrf}"></form>"#,
                id = p.id,
                csrf = esc(page.csrf.unwrap_or("")),
            ),
        ),
        _ => (String::new(), String::new()),
    };
    let view = match post {
        Some(p) if p.id > 0 && p.status == "published" => format!(
            r#"<a class="link" href="/post/{slug}" target="_blank" rel="noopener">View</a>"#,
            slug = url_encode(&p.slug)
        ),
        _ => String::new(),
    };
    let publish_label = if status == "published" {
        "Save changes"
    } else {
        "Publish"
    };
    let body = format!(
        r#"<div class="admin-head"><h1>{heading}</h1><a class="link" href="/admin/posts">Back to posts</a></div>
{error}
<form class="editor" method="post" action="/admin/posts/save" data-editor>
  <input type="hidden" name="_csrf" value="{csrf}">
  <input type="hidden" name="id" value="{id}">
  <div class="editor__grid">
    <div class="editor__fields">
      <div class="field"><label for="post-title">Headline</label><input class="input input--title" id="post-title" name="title" required maxlength="200" value="{title}" data-title></div>
      <div class="editor__pair">
        <div class="field"><label for="post-slug">Slug</label><input class="input" id="post-slug" name="slug" maxlength="80" value="{slug}" data-slug placeholder="made-from-the-headline"></div>
        <div class="field"><label for="post-section">Section</label><input class="input" id="post-section" name="section" maxlength="40" value="{section}" placeholder="Notes"></div>
      </div>
      <div class="field"><label for="post-dek">Standfirst</label><input class="input" id="post-dek" name="dek" maxlength="300" value="{dek}" placeholder="One sentence under the headline."></div>
      <div class="field"><label for="post-body">The story</label><textarea class="textarea textarea--body" id="post-body" name="body" rows="18" required data-body>{body}</textarea><p class="help">Markdown: headings, bold, italic, links, lists, quotes, code, and images from /media.</p></div>
      <div class="field"><label for="post-tags">Tags</label><input class="input" id="post-tags" name="tags" value="{tags}" placeholder="Termux, Rust, Design"><p class="help">Comma separated, up to eight.</p></div>
      <div class="editor__actions">
        <button class="btn btn--primary" type="submit" name="status" value="published">{publish_label}</button>
        <button class="btn btn--secondary" type="submit" name="status" value="draft">Save draft</button>
        {delete}
        {view}
      </div>
    </div>
    <aside class="editor__preview">
      <p class="editor__preview-label">Preview</p>
      <div class="preview prose" data-preview aria-live="polite" aria-busy="false"><p class="muted">The preview appears here as you write.</p></div>
    </aside>
  </div>
</form>
{delete_form}"#,
        heading = heading,
        csrf = esc(page.csrf.unwrap_or("")),
        id = id,
        title = title,
        slug = slug,
        section = section,
        dek = dek,
        body = body,
        tags = esc(tags),
        publish_label = publish_label,
        delete = delete,
        delete_form = delete_form,
        view = view,
        error = notice(error, "error"),
    );
    page.admin_layout(heading, "/admin/posts", &body, &notice(notice_msg, "ok"))
}

pub fn admin_media_page(page: &Page<'_>, media: &[Media], notice_msg: &str, error: &str) -> String {
    let items: String = media
        .iter()
        .map(|m| {
            format!(
                r#"<figure class="media-card">
  <img src="/media/{file}" alt="" loading="lazy" width="320" height="213">
  <figcaption>
    <span class="media-card__name">{orig}</span>
    <span class="muted num">{size}</span>
    <span class="muted num">{date}</span>
    <code class="media-card__path">/media/{file}</code>
    <span class="media-card__acts">
      <button class="btn btn--quiet btn--small" type="button" data-copy="/media/{file}">Copy path</button>
      <form method="post" action="/admin/media/{id}/delete" data-confirm="Delete this file?"><input type="hidden" name="_csrf" value="{csrf}"><button class="btn btn--quiet btn--small" type="submit">Delete</button></form>
      <form method="post" action="/admin/media/{id}/portrait"><input type="hidden" name="_csrf" value="{csrf}"><button class="btn btn--quiet btn--small" type="submit">Set as portrait</button></form>
    </span>
  </figcaption>
</figure>"#,
                file = esc(&m.filename),
                orig = esc(&m.original_name),
                size = crate::util::bytes_human(m.bytes as u64),
                date = esc(&format_date(m.created_at)),
                id = m.id,
                csrf = esc(page.csrf.unwrap_or("")),
            )
        })
        .collect();
    let empty = if media.is_empty() {
        r#"<p class="muted">No files yet. Upload a picture and it can go into any story.</p>"#
    } else {
        ""
    };
    let body = format!(
        r#"<div class="admin-head"><h1>Media</h1></div>
{error}
<form class="upload" method="post" action="/admin/media" enctype="multipart/form-data">
  <input type="hidden" name="_csrf" value="{csrf}">
  <div class="field"><label for="media-file">A picture for the paper</label><input class="input" id="media-file" type="file" name="file" accept="image/png,image/jpeg,image/gif,image/webp,image/avif" required><p class="help">PNG, JPEG, GIF, WebP or AVIF. Up to 8 MB.</p></div>
  <button class="btn btn--primary" type="submit">Upload</button>
</form>
{empty}
<div class="media-grid">{items}</div>"#,
        csrf = esc(page.csrf.unwrap_or("")),
    );
    page.admin_layout("Media", "/admin/media", &body, &notice(notice_msg, "ok"))
}

pub fn admin_comments_page(
    page: &Page<'_>,
    comments: &[CommentWithPost],
    notice_msg: &str,
) -> String {
    let rows: String = comments
        .iter()
        .map(|c| {
            format!(
                r#"<tr>
  <td class="table__main"><span class="note__who">{who}</span><p class="table__body">{body}</p></td>
  <td><a class="link" href="/post/{slug}">{title}</a></td>
  <td class="table__date">{date}</td>
  <td class="table__act"><form method="post" action="/admin/comments/{id}/delete"><input type="hidden" name="_csrf" value="{csrf}"><button class="btn btn--quiet btn--small" type="submit">Delete</button></form></td>
</tr>"#,
                who = esc(&c.author),
                body = esc(&truncate(&c.body, 300)),
                slug = url_encode(&c.post_slug),
                title = esc(&c.post_title),
                date = esc(&format_date(c.created_at)),
                id = c.id,
                csrf = esc(page.csrf.unwrap_or("")),
            )
        })
        .collect();
    let empty = if comments.is_empty() {
        r#"<p class="muted">No notes yet. When readers write in the margin they appear here.</p>"#
    } else {
        ""
    };
    let body = format!(
        r#"<div class="admin-head"><h1>Comments</h1></div>
{empty}
<div class="table-wrap"><table class="table"><thead><tr><th scope="col">Note</th><th scope="col">Story</th><th scope="col">Written</th><th scope="col"><span class="visually-hidden">Actions</span></th></tr></thead><tbody>{rows}</tbody></table></div>"#
    );
    page.admin_layout(
        "Comments",
        "/admin/comments",
        &body,
        &notice(notice_msg, "ok"),
    )
}

pub fn not_found_page(page: &Page<'_>) -> String {
    let body = r#"<section class="page-block">
  <div class="container">
    <header class="page-head"><h1>This page never went to press.</h1><p class="lead">The address is wrong, or the story was pulled.</p></header>
    <p><a class="btn btn--primary" href="/">Back to the front page</a></p>
  </div>
</section>"#;
    page.layout("Not found", "This page never went to press.", body)
}

// ---- small pieces -----------------------------------------------------------

fn post_href(p: &Post) -> String {
    format!("/post/{}", url_encode(&p.slug))
}

fn post_row(p: &Post) -> String {
    format!(
        r#"<article class="row">
  <div class="row__lead">
    <h3 class="row__title"><a href="{href}">{title}</a></h3>
    <p class="row__meta">{section}<time datetime="{iso}">{date}</time></p>
  </div>
  <p class="row__dek">{dek}</p>
  <p class="row__notes num">{notes} {note_word}</p>
</article>"#,
        section = if p.section.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="row__section">{}</span>"#, esc(&p.section))
        },
        href = post_href(p),
        title = esc(&p.title),
        dek = esc(&truncate(&p.dek, 80)),
        iso = iso_date(p.public_date()),
        date = esc(&format_date(p.public_date())),
        notes = p.comments,
        note_word = if p.comments == 1 { "note" } else { "notes" },
    )
}

fn monogram(name: &str, class: &str) -> String {
    let letter: String = name
        .trim()
        .chars()
        .next()
        .filter(|c| c.is_alphanumeric())
        .unwrap_or('?')
        .to_uppercase()
        .collect();
    format!(
        r#"<span class="{class}" aria-hidden="true">{}</span>"#,
        esc(&letter)
    )
}

fn first_sentence(body: &str) -> String {
    for block in body.split("\n\n") {
        let b = block.trim();
        if b.is_empty()
            || b.starts_with('#')
            || b.starts_with("```")
            || b.starts_with("~~~")
            || b.starts_with("> ")
            || b.starts_with("- ")
            || b.starts_with("* ")
            || b.starts_with("+ ")
            || b.starts_with("1. ")
            || b == "---"
        {
            continue;
        }
        let mut end = b.len();
        for (i, c) in b.char_indices() {
            if (c == '.' || c == '?' || c == '!') && b[i + c.len_utf8()..].starts_with(' ') {
                end = i + c.len_utf8();
                break;
            }
        }
        let sentence = &b[..end];
        return crate::util::truncate_chars(sentence, 240);
    }
    String::new()
}

fn iso_date(ts: i64) -> String {
    let (y, m, d, _) = crate::util::date_parts(ts);
    format!("{y:04}-{m:02}-{d:02}")
}

fn truncate(s: &str, max: usize) -> String {
    crate::util::truncate_chars(s, max)
}
