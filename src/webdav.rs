use anyhow::{Result, ensure};
use reqwest::{Client, Method, Url, redirect::Policy};
use std::{collections::HashSet, time::Duration};

pub async fn list(url: &str) -> Result<Vec<String>> {
    let mut url = crate::model::parse_url(url)?;
    ensure!(
        url.scheme() == "https" && url.path().ends_with('/'),
        "Enter a public HTTPS WebDAV directory URL ending in /."
    );
    url.set_fragment(None);
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(20))
        .build()?;
    let mut response = client
        .request(Method::from_bytes(b"PROPFIND")?, url.clone())
        .header("Depth", "1")
        .header("Content-Type", "application/xml")
        .body(r#"<propfind xmlns="DAV:"><prop><resourcetype/></prop></propfind>"#)
        .send()
        .await?;
    ensure!(
        response.status().as_u16() == 207,
        "WebDAV listing returned HTTP {}.",
        response.status()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 1024 * 1024,
            "The WebDAV response exceeds 1 MiB."
        );
        bytes.extend_from_slice(&chunk);
    }
    files(&url, std::str::from_utf8(&bytes)?)
}

fn files(url: &Url, xml: &str) -> Result<Vec<String>> {
    let xml = roxmltree::Document::parse(xml)?;
    let dav = |name| ("DAV:", name);
    ensure!(
        xml.root_element().has_tag_name(dav("multistatus")),
        "Expected a WebDAV multistatus response."
    );
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for entry in xml
        .root_element()
        .children()
        .filter(|node| node.has_tag_name(dav("response")))
    {
        if entry
            .descendants()
            .any(|node| node.has_tag_name(dav("collection")))
        {
            continue;
        }
        let Some(href) = entry
            .children()
            .find(|node| node.has_tag_name(dav("href")))
            .and_then(|node| node.text())
        else {
            continue;
        };
        if let Ok(mut file) = url.join(href.trim())
            && file.origin() == url.origin()
            && file.username().is_empty()
            && file.password().is_none()
            && file
                .path()
                .strip_prefix(url.path())
                .is_some_and(|part| !part.is_empty() && !part.contains('/'))
        {
            file.set_fragment(None);
            let file: String = file.into();
            if seen.insert(file.clone()) {
                files.push(file);
            }
            if files.len() >= 500 {
                break;
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_files_in_the_selected_directory() {
        let url = Url::parse("https://example.test/files/").unwrap();
        let xml = r#"<d:multistatus xmlns:d="DAV:">
          <d:response><d:href>/files/one.zip</d:href></d:response>
          <d:response><d:href>https://outside.test/files/one.zip</d:href></d:response>
          <d:response><d:href>/files/sub</d:href><d:collection/></d:response>
          <d:response><d:href>/files/nested/two.zip</d:href></d:response>
          <d:response><d:href>/outside.zip</d:href></d:response>
        </d:multistatus>"#;
        assert_eq!(
            files(&url, xml).unwrap(),
            ["https://example.test/files/one.zip"]
        );
    }
}
