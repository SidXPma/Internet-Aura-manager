use crate::transfer::Transfer;
use anyhow::{Context, Result, ensure};
use ego_tree::iter::Edge;
use futures_util::{StreamExt, stream};
use reqwest::{
    Client, Url,
    header::{ACCEPT_ENCODING, CONTENT_TYPE},
};
use scraper::{Html, Node, Selector};
use std::{
    collections::{HashMap, HashSet},
    io::Write,
};
use zip::{ZipWriter, write::SimpleFileOptions};

const MIB: usize = 1024 * 1024;
const MAX_PAGES: usize = 20;
const MAX_IMAGES: usize = 150;
const MAX_BYTES: usize = 100 * MIB;
const STYLE: &str = "body{max-width:52rem;margin:3rem auto;padding:0 1.4rem;font:17px/1.65 system-ui;color:#22243a;background:white;overflow-wrap:anywhere}a{color:#594ad8}h1,h2,h3{line-height:1.25}pre,table{display:block;overflow:auto}pre,blockquote{background:#f4f5fb;padding:1em;border-radius:.5rem}img{max-width:100%;height:auto}td,th{padding:.35em .65em;border:1px solid #ddd}aside{padding:.8rem 1rem;font-size:.85rem;border-bottom:1px solid #c3c5d8;color:#61637a}table{border-collapse:collapse}@media(prefers-color-scheme:dark){body{background:#151620;color:#eee}a{color:#b3a7ff}aside{color:#aaa}pre,blockquote{background:#242633}}";

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn resolve(base: &Url, path: &str) -> Option<Url> {
    let mut url = base.join(path.trim()).ok()?;
    url.set_fragment(None);
    (url.origin() == base.origin() && url.username().is_empty() && url.password().is_none())
        .then_some(url)
}

fn candidates(doc: &str, base: &Url) -> (Vec<Url>, Vec<Url>) {
    let tree = Html::parse_document(doc);
    let mut links = Vec::new();
    let mut images = Vec::new();
    for node in tree.select(&Selector::parse("a[href],img[src]").unwrap()) {
        let el = node.value();
        if let Some(s) = el.attr("href")
            && let Some(url) = resolve(base, s)
        {
            let path = url.path().to_ascii_lowercase();
            let leaf = path.rsplit('/').next().unwrap_or_default();
            if links.len() < 512
                && (!leaf.contains('.') || leaf.ends_with(".html") || leaf.ends_with(".htm"))
            {
                links.push(url);
            }
        } else if let Some(s) = el.attr("src")
            && images.len() < MAX_IMAGES
            && let Some(url) = resolve(base, s)
        {
            images.push(url);
        }
    }
    (links, images)
}

fn page_name(i: usize) -> String {
    if i == 0 {
        "index.html".into()
    } else {
        format!("page-{i}.html")
    }
}

// Serialize only reading content. Source scripts, form controls, CSS, event
// handlers, frames, redirects and third-party requests never enter the ZIP.
fn render(
    doc: &str,
    base: &Url,
    pages: &HashMap<Url, usize>,
    images: &HashMap<Url, String>,
) -> String {
    const BLOCKED: &[&str] = &[
        "script", "noscript", "style", "iframe", "object", "template", "svg", "canvas", "select",
        "button", "textarea", "audio", "video",
    ];
    const TAGS: &[&str] = &[
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "p",
        "span",
        "main",
        "section",
        "article",
        "header",
        "nav",
        "footer",
        "div",
        "code",
        "pre",
        "strong",
        "em",
        "b",
        "i",
        "small",
        "s",
        "sub",
        "sup",
        "u",
        "ol",
        "ul",
        "li",
        "blockquote",
        "figure",
        "figcaption",
        "time",
        "table",
        "thead",
        "tbody",
        "tr",
        "th",
        "td",
        "dl",
        "dt",
        "dd",
        "details",
        "summary",
        "kbd",
        "mark",
        "a",
    ];
    let tree = Html::parse_document(doc);
    let title = tree
        .select(&Selector::parse("title").unwrap())
        .next()
        .map(|e| e.text().collect::<String>())
        .unwrap_or_else(|| base.host_str().unwrap_or_default().to_owned());
    let mut out = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width, initial-scale=1'><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src 'self' file:; base-uri 'none'; form-action 'none'\"><title>{}</title><style>{STYLE}</style><aside><a href=\"index.html\">Start page</a> · Offline copy of {} · <a rel=\"noreferrer\" href=\"{}\">Original page</a></aside>",
        escape(&title),
        escape(base.host_str().unwrap_or_default()),
        escape(base.as_str())
    );
    let mut blocked = 0;
    let body = tree
        .select(&Selector::parse("body").unwrap())
        .next()
        .unwrap_or_else(|| tree.root_element());
    for edge in body.traverse() {
        let (node, opening) = match edge {
            Edge::Open(n) => (n, true),
            Edge::Close(n) => (n, false),
        };
        match node.value() {
            Node::Text(text) if opening && blocked == 0 => out.push_str(&escape(text)),
            Node::Element(el) => {
                let tag = el.name();
                if BLOCKED.contains(&tag) {
                    if opening {
                        blocked += 1;
                    } else {
                        blocked -= 1;
                    }
                    continue;
                }
                if blocked != 0 {
                    continue;
                }
                if opening && tag == "img" {
                    let alt = escape(el.attr("alt").unwrap_or_default());
                    if let Some(src) = el
                        .attr("src")
                        .and_then(|s| resolve(base, s))
                        .and_then(|url| images.get(&url))
                    {
                        out.push_str(&format!("<img src=\"{src}\" alt=\"{alt}\">"));
                    } else {
                        out.push_str(&alt);
                    }
                } else if opening && (tag == "br" || tag == "hr") {
                    out.push_str(&format!("<{tag}>"));
                } else if TAGS.contains(&tag) {
                    if !opening {
                        out.push_str(&format!("</{tag}>"));
                        continue;
                    }
                    out.push_str(&format!("<{tag}"));
                    if let Some(id) = el.attr("id") {
                        out.push_str(&format!(" id=\"{}\"", escape(id)));
                    }
                    if tag == "a"
                        && let Some(mut link) = el.attr("href").and_then(|s| base.join(s).ok())
                        && matches!(link.scheme(), "http" | "https")
                        && link.username().is_empty()
                        && link.password().is_none()
                    {
                        let fragment = link.fragment().map(|s| format!("#{s}")).unwrap_or_default();
                        link.set_fragment(None);
                        let target = pages
                            .get(&link)
                            .map(|i| page_name(*i))
                            .unwrap_or_else(|| link.to_string());
                        out.push_str(&format!(
                            " rel=\"noreferrer\" href=\"{}{}\"",
                            escape(&target),
                            escape(&fragment)
                        ));
                    }
                    out.push('>');
                }
            }
            _ => {}
        }
    }
    out
}

fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

impl Transfer {
    async fn read_page(&self, client: &Client, url: &Url) -> Result<(Url, String)> {
        let response = client
            .get(url.clone())
            .header(ACCEPT_ENCODING, "identity")
            .send()
            .await?;
        let response = crate::transfer::check_status(response)?;
        let actual = response.url().clone();
        let mime = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|s| s.to_str().ok())
            .unwrap_or("");
        ensure!(
            response.status() == 200 && mime.to_ascii_lowercase().starts_with("text/html"),
            "Expected an HTML page"
        );
        let data = self.bounded(response, 3 * MIB).await?;
        Ok((actual, String::from_utf8_lossy(&data).into_owned()))
    }

    pub async fn offline(&self, start: Url, site: bool) -> Result<()> {
        let file = self.stream_file(None, None)?;
        let mut archive = ZipWriter::new(file);
        let client = Self::scoped_client(&start)?;
        let mut pages = vec![(start.clone(), 0)];
        let mut seen = HashSet::from([start]);
        let mut images = Vec::new();
        let mut image_seen = HashSet::new();
        let mut documents = Vec::new();
        let mut names = HashMap::new();
        let mut size = 0;
        let mut cursor = 0;
        while cursor < pages.len() {
            let (base, depth) = pages[cursor].clone();
            cursor += 1;
            self.job.lock().unwrap().phase = format!("Reading page {cursor}");
            let (actual, doc) = match self.read_page(&client, &base).await {
                Ok(p) => p,
                Err(e) if cursor == 1 => return Err(e).context("Could not save the starting page"),
                Err(_) => continue,
            };
            if let Some(&existing) = names.get(&actual) {
                names.insert(base, existing);
                continue;
            }
            size += doc.len();
            ensure!(size <= MAX_BYTES, "Offline archive is too large");
            self.job.lock().unwrap().done = size as u64;
            let (links, pics) = candidates(&doc, &actual);
            if site && depth < 2 {
                for link in links {
                    if pages.len() >= MAX_PAGES {
                        break;
                    }
                    if seen.insert(link.clone()) {
                        pages.push((link, depth + 1));
                    }
                }
            }
            for url in pics {
                if images.len() >= MAX_IMAGES {
                    break;
                }
                if image_seen.insert(url.clone()) {
                    images.push(url);
                }
            }
            names.insert(base, documents.len());
            names.insert(actual.clone(), documents.len());
            documents.push((actual, doc));
        }
        let mut saved = HashMap::new();
        let client = &client;
        let image_count = images.len();
        let mut assets = stream::iter(images.into_iter().map(|url| async move {
            let r = client
                .get(url.clone())
                .header(ACCEPT_ENCODING, "identity")
                .send()
                .await?;
            ensure!(r.status() == 200, "Image unavailable");
            Ok::<_, anyhow::Error>((url, self.bounded(r, 8 * MIB).await?))
        }))
        .buffered(self.connections.min(4));
        let mut index = 0;
        while let Some(result) = assets.next().await {
            index += 1;
            self.job.lock().unwrap().phase = format!("Image {index} of {image_count}");
            let Ok((url, data)) = result else { continue };
            let Some(ext) = image_type(&data) else {
                continue;
            };
            if size + data.len() > MAX_BYTES {
                break;
            }
            size += data.len();
            let name = format!("images/{index}.{ext}");
            archive.start_file(
                &name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )?;
            archive.write_all(&data)?;
            saved.insert(url, name);
            self.job.lock().unwrap().done = size as u64;
        }
        self.job.lock().unwrap().phase = "Building archive".into();
        for (i, (url, doc)) in documents.iter().enumerate() {
            let html = render(doc, url, &names, &saved);
            archive.start_file(page_name(i), SimpleFileOptions::default())?;
            archive.write_all(html.as_bytes())?;
            tokio::task::yield_now().await;
        }
        let length = archive.finish()?.metadata()?.len();
        let mut j = self.job.lock().unwrap();
        j.summary = format!(
            "{} page(s) · {} of {} images · Extract and open index.html",
            documents.len(),
            saved.len(),
            image_count
        );
        j.done = length;
        j.total = Some(length);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_links_without_active_content() {
        let base = Url::parse("https://example.org/").unwrap();
        let html = r#"<h1>Book</h1><a href="/p#a">link</a><script>unsafe()</script><img src="i" onerror="bad()"><a href="javascript:no()">ignore</a>"#;
        let (links, pics) = candidates(html, &base);
        assert_eq!(links.len(), 1);
        let result = render(
            html,
            &base,
            &HashMap::from([(links[0].clone(), 1)]),
            &HashMap::from([(pics[0].clone(), "images/1.png".into())]),
        );
        assert!(result.contains("page-1.html#a") && result.contains("images/1.png"));
        assert!(
            !result.contains("unsafe()")
                && !result.contains("onerror")
                && !result.contains("javascript:")
        );
    }
}
