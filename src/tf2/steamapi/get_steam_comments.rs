use super::SteamProfileComment;
use crate::models::steamid::SteamID;
use jiff::Timestamp;
use reqwest::{StatusCode, header::RETRY_AFTER};
use serde::Deserialize;
use std::time::Duration;

const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(super) enum CommentsFetchError {
    PrivateProfile,
    RateLimited(Duration),
    Request(reqwest::Error),
    InvalidReply,
}

#[derive(Debug, Deserialize)]
struct Reply {
    success: bool,
    comments_html: Option<String>,
    error: Option<String>,
}

impl Reply {
    fn into_comments(self) -> Result<Vec<SteamProfileComment>, CommentsFetchError> {
        match (self.success, self.comments_html, self.error.as_deref()) {
            (true, Some(html), _) => Ok(parse_comments(&html)),
            (false, _, Some("This profile is private.")) => Err(CommentsFetchError::PrivateProfile),
            _ => Err(CommentsFetchError::InvalidReply),
        }
    }
}

pub(super) fn get_steam_profile_comments(
    steam_id: u64,
) -> Result<Vec<SteamProfileComment>, CommentsFetchError> {
    let url = format!(
        "https://steamcommunity.com/comment/Profile/render/{}/-1/?start=0&totalcount=338&count=50&sessionid=&feature2=-1",
        steam_id
    );

    let response = reqwest::blocking::get(&url).map_err(CommentsFetchError::Request)?;
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        let retry_after = response.headers().get(RETRY_AFTER);
        let delay = retry_after
            .and_then(|value| value.to_str().ok())
            .and_then(|value| parse_retry_after(value, Timestamp::now()))
            .unwrap_or(DEFAULT_RETRY_DELAY);
        return Err(CommentsFetchError::RateLimited(
            delay.max(Duration::from_secs(1)),
        ));
    }

    response
        .error_for_status()
        .and_then(|response| response.json::<Reply>())
        .map_err(CommentsFetchError::Request)?
        .into_comments()
}

fn parse_retry_after(value: &str, now: Timestamp) -> Option<Duration> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let date = jiff::fmt::rfc2822::parse(value).ok()?;
    Duration::try_from(date.timestamp().duration_since(now)).ok()
}

fn parse_comments(html: &str) -> Vec<SteamProfileComment> {
    let document = scraper::Html::parse_document(html);
    let selector = scraper::Selector::parse("div.commentthread_comment").unwrap();
    let mut comments = Vec::new();

    for comment in document.select(&selector) {
        // println!("Comment: {:?}", comment);
        let author = comment
            .select(&scraper::Selector::parse("a.commentthread_author_link").unwrap())
            .next()
            .unwrap()
            .text()
            .collect::<String>()
            .trim()
            .to_string();
        let author_steamid32 = comment
            .select(&scraper::Selector::parse("a.commentthread_author_link").unwrap())
            .next()
            .unwrap()
            .value()
            .attr("data-miniprofile")
            .unwrap()
            .trim()
            .to_string();
        let avatar_thumb = comment
            .select(&scraper::Selector::parse(".commentthread_comment_avatar a img").unwrap())
            .next()
            .and_then(|image| image.value().attr("src"))
            .map(|url| {
                if url.starts_with("//") {
                    format!("https:{url}")
                } else {
                    url.to_owned()
                }
            })
            .unwrap_or_default();
        let body = comment
            .select(&scraper::Selector::parse("div.commentthread_comment_text").unwrap())
            .next()
            .unwrap();
        let comment = comment_text(body);

        comments.push(SteamProfileComment {
            name: author,
            avatar_thumb,
            steamid: SteamID::from_steam_id32(&author_steamid32),
            comment,
        });
    }

    comments
}

/// Keep Steam's explicit line breaks and the spacing used by Unicode drawings.
fn comment_text(body: scraper::ElementRef<'_>) -> String {
    use scraper::node::Node;

    let mut nodes = body
        .descendants()
        .filter(|node| match node.value() {
            Node::Text(_) => true,
            Node::Element(element) => element.name() == "br",
            _ => false,
        })
        .peekable();
    let mut text = String::new();
    let mut first = true;
    while let Some(node) = nodes.next() {
        match node.value() {
            Node::Text(value) => {
                let mut value: &str = value;
                // Steam pads the body with source newlines and tabs. Remove only
                // that padding, preserving spaces, NBSPs and explicit <br> lines.
                if first {
                    value = value.trim_start_matches(['\r', '\n', '\t']);
                }
                if nodes.peek().is_none() {
                    value = value.trim_end_matches(['\r', '\n', '\t']);
                }
                text.push_str(value);
            }
            Node::Element(_) => text.push('\n'),
            _ => unreachable!(),
        }
        first = false;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_private_profile_reply_without_comment_html() {
        let reply: Reply =
            serde_json::from_str(r#"{"success":false,"error":"This profile is private."}"#)
                .unwrap();
        assert!(matches!(
            reply.into_comments(),
            Err(CommentsFetchError::PrivateProfile)
        ));
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_dates() {
        let now = Timestamp::UNIX_EPOCH;
        assert_eq!(parse_retry_after("90", now), Some(Duration::from_secs(90)));
        assert_eq!(
            parse_retry_after("Thu, 01 Jan 1970 00:01:30 GMT", now),
            Some(Duration::from_secs(90))
        );
        assert_eq!(parse_retry_after("invalid", now), None);
    }

    fn parse_body(body: &str) -> String {
        let html = format!(
            r#"<div class="commentthread_comment">
                <a class="commentthread_author_link" data-miniprofile="123">Artist</a>
                <div class="commentthread_comment_text">{body}</div>
            </div>"#
        );
        parse_comments(&html).remove(0).comment
    }

    #[test]
    fn preserves_unicode_art_line_breaks_and_spacing() {
        assert_eq!(
            parse_body("\n\t\t  ░█  <br> ╔══╗<br/> ╚══╝  \t\t"),
            "  ░█  \n ╔══╗\n ╚══╝  "
        );
    }

    #[test]
    fn preserves_blank_lines_and_decodes_nested_text_and_entities() {
        assert_eq!(
            parse_body("\n\t<br><br>A <b>&amp;</b> B&nbsp; C<br><br>\t\n"),
            "\n\nA & B\u{a0} C\n\n"
        );
        assert_eq!(parse_body("  spaced  "), "  spaced  ");
        assert_eq!(parse_body(""), "");
    }

    #[test]
    fn parses_comment_author_thumbnail_and_handles_missing_images() {
        let comments = parse_comments(
            r#"
            <div class="commentthread_comment">
                <div class="commentthread_comment_avatar">
                    <div class="profile_avatar_frame"><picture><img src="https://example.com/frame.png"></picture></div>
                    <a><img src="//avatars.steamstatic.com/example.jpg"></a>
                </div>
                <a class="commentthread_author_link" data-miniprofile="123">Example Player</a>
                <div class="commentthread_comment_text">Hello &amp; welcome!</div>
            </div>
            <div class="commentthread_comment">
                <a class="commentthread_author_link" data-miniprofile="456">Another Player</a>
                <div class="commentthread_comment_text">No avatar</div>
            </div>
        "#,
        );
        assert_eq!(comments.len(), 2);
        assert_eq!(comments[0].name, "Example Player");
        assert_eq!(
            comments[0].avatar_thumb,
            "https://avatars.steamstatic.com/example.jpg"
        );
        assert_eq!(comments[0].comment, "Hello & welcome!");
        assert!(comments[1].avatar_thumb.is_empty());
        assert_eq!(comments[1].comment, "No avatar");
    }
}
