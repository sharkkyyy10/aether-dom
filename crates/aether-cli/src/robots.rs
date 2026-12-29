//! `robots.txt` rules, following RFC 9309: the most specific matching rule wins, and `Allow` wins ties.

/// Rules that apply to one user agent.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Robots {
    rules: Vec<(bool, String)>,
}

impl Robots {
    /// Rules that forbid everything, for sites whose `robots.txt` cannot be read right now.
    #[must_use]
    pub fn closed() -> Self {
        Self {
            rules: vec![(false, "/".to_owned())],
        }
    }

    /// Reads the groups for `agent`, or the `*` groups if there are none.
    #[must_use]
    pub fn parse(text: &str, agent: &str) -> Self {
        let agent = agent.to_ascii_lowercase();
        let (mut own, mut any) = (Vec::new(), Vec::new());
        let mut found_own = false;
        let mut names: Vec<String> = Vec::new();
        let mut in_rules = false;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "user-agent" => {
                    if in_rules {
                        names.clear();
                        in_rules = false;
                    }
                    names.push(value.to_ascii_lowercase());
                    found_own |= value.eq_ignore_ascii_case(&agent);
                }
                kind @ ("allow" | "disallow") => {
                    in_rules = true;
                    if value.is_empty() {
                        continue;
                    }
                    let rule = (kind == "allow", value.to_owned());
                    if names.contains(&agent) {
                        own.push(rule);
                    } else if names.iter().any(|n| n == "*") {
                        any.push(rule);
                    }
                }
                _ => {}
            }
        }
        Self {
            rules: if found_own { own } else { any },
        }
    }

    /// True when the path, with its query, may be fetched.
    #[must_use]
    pub fn allows(&self, path: &str) -> bool {
        self.rules
            .iter()
            .filter(|(_, pattern)| matches(pattern, path))
            .max_by_key(|(allow, pattern)| (pattern.len(), *allow))
            .is_none_or(|(allow, _)| *allow)
    }
}

/// Prefix match with `*` for any run of characters and a final `$` for the end of the path.
fn matches(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = pattern
        .strip_suffix('$')
        .map_or((pattern, false), |p| (p, true));
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|first| path.strip_prefix(first)) else {
        return false;
    };
    let middle: Vec<&str> = parts.collect();
    for (n, part) in middle.iter().enumerate() {
        if anchored && n + 1 == middle.len() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    !anchored || rest.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_rule_wins_and_allow_wins_ties() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /a\nAllow: /a/b\nDisallow: /c\nAllow: /c",
            "aetherdom",
        );
        assert!(!r.allows("/a/x"));
        assert!(r.allows("/a/b/c"));
        assert!(r.allows("/c"));
        assert!(r.allows("/"));
    }

    #[test]
    fn an_own_group_replaces_the_general_one() {
        let text = "User-agent: *\nDisallow: /\n\nUser-agent: other\nUser-agent: AetherDOM # us\nDisallow: /private";
        assert!(Robots::parse(text, "AetherDOM").allows("/x"));
        assert!(!Robots::parse(text, "AetherDOM").allows("/private/x"));
        assert!(!Robots::parse(text, "someone").allows("/x"));
        assert!(
            Robots::parse(
                "User-agent: AetherDOM\nDisallow:\nUser-agent: *\nDisallow: /",
                "AetherDOM"
            )
            .allows("/x")
        );
    }

    #[test]
    fn wildcards_and_anchors() {
        for (pattern, path, want) in [
            ("/*.pdf$", "/a/b.pdf", true),
            ("/*.pdf$", "/a/b.pdf?x", false),
            ("/a*b*c", "/a1b2c3", true),
            ("/a*b*c", "/a1c2b", false),
            ("/x$", "/x", true),
            ("/x$", "/xy", false),
            ("*", "/", true),
            ("/a*a$", "/a", false),
        ] {
            assert_eq!(matches(pattern, path), want, "{pattern} {path}");
        }
    }

    #[test]
    fn no_rules_means_open_and_closed_means_closed() {
        assert!(Robots::parse("", "a").allows("/"));
        assert!(!Robots::closed().allows("/"));
    }
}
