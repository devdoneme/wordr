//! Blocking crawlers: listed in robots.txt for the polite ones, refused by user
//! agent for the rest.

use super::options;

/// Crawlers that collect text for AI models.
pub const AI: [&str; 9] = [
    "GPTBot",
    "ClaudeBot",
    "anthropic-ai",
    "CCBot",
    "Google-Extended",
    "PerplexityBot",
    "Bytespider",
    "Amazonbot",
    "meta-externalagent",
];

/// Words every browser sends, or too short to be a crawler's name.
fn usable(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();

    name.len() >= 3
        && ![
            "mozilla",
            "applewebkit",
            "chrome",
            "safari",
            "gecko",
            "firefox",
            "like gecko",
        ]
        .iter()
        .any(|common| common.contains(&lower))
}

pub fn parse(list: &str) -> Vec<String> {
    list.lines()
        .map(str::trim)
        .filter(|line| usable(line))
        .map(str::to_owned)
        .take(100)
        .collect()
}

/// Every name the site refuses.
pub async fn blocked() -> laravel::Result<Vec<String>> {
    let mut names = parse(&options::get_or("security_blocked_bots", "").await?);

    if options::get_or("security_block_ai", "0").await? == "1" {
        names.extend(AI.map(str::to_owned));
    }

    Ok(names)
}

pub fn matches(agent: &str, names: &[String]) -> bool {
    let agent = agent.to_ascii_lowercase();

    names.iter().any(|name| agent.contains(&name.to_ascii_lowercase()))
}

pub async fn robots_rules() -> laravel::Result<String> {
    Ok(blocked()
        .await?
        .iter()
        .map(|name| format!("\nUser-agent: {name}\nDisallow: /\n"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_cannot_be_blocked_by_accident() {
        let names = parse("AhrefsBot\nmozilla\nchrome\nab\n  SemrushBot  ");

        assert_eq!(names, ["AhrefsBot", "SemrushBot"]);
        assert!(matches("Mozilla/5.0 (compatible; ahrefsbot/7.0)", &names));
        assert!(!matches("Mozilla/5.0 Chrome/120 Safari/537", &names));
    }
}
