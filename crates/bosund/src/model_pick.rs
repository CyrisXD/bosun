//! Where the main bot's bots run: the owner names a model and maybe a place ("Qwen on
//! OpenRouter"); the daemon finds that model in that place, or in the one place that has it. A
//! model several places serve, with no place named, is a question for the owner, never a silent
//! pick, and the reply always says where the bot runs.

use bosun_proto::{ModelGroup, ServedModel};

use crate::Daemon;

/// A model and the place it runs from, as a bot stores them.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    /// `""`: the agent's own sign-in; else as [`ModelGroup::source`].
    pub source: String,
    /// The model's exact id in that place; `None`: the place's default.
    pub model: Option<String>,
    /// "OpenRouter", "On this computer · Splash", "Pi’s own sign-ins and keys".
    pub label: String,
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// The groups a place the owner named means: `signin`, a source id, a kind (`openrouter`,
/// `local`), a local server (`splash`) or words of its label ("this mac", "anthropic").
fn groups_named<'a>(groups: &'a [ModelGroup], named: &str) -> Vec<&'a ModelGroup> {
    let n = norm(named);
    let n = n.trim_start_matches("on ").trim();
    let exact: Vec<&ModelGroup> = groups
        .iter()
        .filter(|g| {
            (!g.source.is_empty() && norm(&g.source) == n)
                || norm(&g.label) == n
                || (g.kind == "signin" && matches!(n, "signin" | "sign-in" | "sign in" | "subscription"))
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    groups
        .iter()
        .filter(|g| {
            g.kind == n
                || (g.kind == "local" && matches!(n, "local" | "this mac" | "mac"))
                || (n.len() >= 3 && norm(&g.label).contains(n))
        })
        .collect()
}

/// The models of a group a name means: its exact id, or an id that ends in `/name` (Pi and
/// OpenRouter put the provider first). Case does not matter.
fn models_named<'a>(g: &'a ModelGroup, named: &str) -> Vec<&'a ServedModel> {
    let n = norm(named);
    if let Some(m) = g.models.iter().find(|m| norm(&m.id) == n) {
        return vec![m];
    }
    g.models.iter().filter(|m| norm(&m.id).ends_with(&format!("/{n}"))).collect()
}

/// Up to eight models of the groups whose id has every word of `named`, for an error that helps.
fn near(groups: &[&ModelGroup], named: &str) -> String {
    let words: Vec<String> = norm(named)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    let mut out: Vec<String> = vec![];
    for g in groups {
        for m in &g.models {
            let id = norm(&m.id);
            if words.iter().any(|w| id.contains(w.as_str())) && out.len() < 8 {
                out.push(format!("{} ({})", m.id, g.label));
            }
        }
    }
    if out.is_empty() { String::new() } else { format!(" Close: {}.", out.join(", ")) }
}

fn places(groups: &[ModelGroup]) -> String {
    groups.iter().map(|g| g.label.clone()).collect::<Vec<_>>().join(", ")
}

/// Pick the place and model from what the agent can run. Pure, for tests.
pub fn pick_in(groups: &[ModelGroup], model: Option<&str>, source: Option<&str>) -> Result<Pick, String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let source = source.map(str::trim).filter(|s| !s.is_empty());
    let pick = |g: &ModelGroup, m: Option<String>| Pick {
        source: g.source.clone(),
        model: m,
        label: g.label.clone(),
    };
    if let Some(named) = source {
        let hits = groups_named(groups, named);
        let g = match hits.as_slice() {
            [] => {
                return Err(format!(
                    "this agent has no model source called {named:?}. It can run from: {}. A server on this computer \
                     shows only while it runs; the owner adds OpenRouter and keys in Settings › Models.",
                    places(groups)
                ));
            }
            [g] => *g,
            more => {
                let names: Vec<&str> = more.iter().map(|g| g.label.as_str()).collect();
                return Err(format!("{named:?} could be {}: name one", names.join(" or ")));
            }
        };
        let Some(m) = model else { return Ok(pick(g, None)) };
        // A place that could not list its models takes the name as given.
        if g.models.is_empty() {
            return Ok(pick(g, Some(m.to_string())));
        }
        return match models_named(g, m).as_slice() {
            [one] => Ok(pick(g, Some(one.id.clone()))),
            [] => Err(format!("{} has no model called {m:?}.{}", g.label, near(&[g], m))),
            many => {
                let ids: Vec<&str> = many.iter().map(|x| x.id.as_str()).collect();
                Err(format!(
                    "{} has several models called {m:?}: {}. Use the full id.",
                    g.label,
                    ids.join(", ")
                ))
            }
        };
    }
    let Some(m) = model else {
        // No model and no place: the agent's sign-in and its default.
        return Ok(match groups.iter().find(|g| g.kind == "signin") {
            Some(g) => pick(g, None),
            None => Pick { source: String::new(), model: None, label: String::new() },
        });
    };
    let mut hits: Vec<(&ModelGroup, Vec<&ServedModel>)> =
        groups.iter().map(|g| (g, models_named(g, m))).filter(|(_, ms)| !ms.is_empty()).collect();
    match hits.len() {
        0 if groups.iter().all(|g| g.models.is_empty()) => {
            // Nothing could be listed: the sign-in, with the name as given.
            Ok(match groups.iter().find(|g| g.kind == "signin") {
                Some(g) => pick(g, Some(m.to_string())),
                None => Pick { source: String::new(), model: Some(m.to_string()), label: String::new() },
            })
        }
        0 => {
            let all: Vec<&ModelGroup> = groups.iter().collect();
            Err(format!("no model source of this harness has a model called {m:?}.{}", near(&all, m)))
        }
        1 => {
            let (g, ms) = hits.remove(0);
            match ms.as_slice() {
                [one] => Ok(pick(g, Some(one.id.clone()))),
                many => {
                    let ids: Vec<&str> = many.iter().map(|x| x.id.as_str()).collect();
                    Err(format!(
                        "{} has several models called {m:?}: {}. Use the full id.",
                        g.label,
                        ids.join(", ")
                    ))
                }
            }
        }
        _ => {
            let names: Vec<&str> = hits.iter().map(|(g, _)| g.label.as_str()).collect();
            Err(format!(
                "{m:?} runs from several places: {}. Unless the owner already said which, ask them with card_ask, \
                 then call again with `source`. Never pick one for them.",
                names.join(", ")
            ))
        }
    }
}

impl Daemon {
    /// Pick where a bot on `harness` runs `model`, from the place the owner named if any.
    pub async fn pick_model(
        &self,
        harness: &str,
        model: Option<&str>,
        source: Option<&str>,
    ) -> Result<Pick, String> {
        let groups = self.model_groups(harness).await.unwrap_or_default();
        pick_in(&groups, model, source)
    }

    /// Every place a bot on `harness` can run from, with its models whose id has `search`, for
    /// the main bot's `model_list`.
    pub async fn model_list_text(&self, harness: &str, search: Option<&str>) -> String {
        let Some(groups) = self.model_groups(harness).await else {
            return format!("{} is not installed on this computer.", crate::agents::agent_name(harness));
        };
        let search = search.map(norm).filter(|s| !s.is_empty());
        let mut out = vec![];
        for g in &groups {
            let ids: Vec<&str> = g
                .models
                .iter()
                .filter(|m| search.as_ref().is_none_or(|s| norm(&m.id).contains(s.as_str())))
                .map(|m| m.id.as_str())
                .collect();
            let source = if g.source.is_empty() { "signin" } else { g.source.as_str() };
            let shown = ids.iter().take(20).copied().collect::<Vec<_>>().join(", ");
            let more = if ids.len() > 20 { format!(" and {} more", ids.len() - 20) } else { String::new() };
            out.push(format!(
                "- {} (source: {source}): {}{more}",
                g.label,
                if ids.is_empty() { "no match".to_string() } else { shown }
            ));
        }
        out.join("\n")
    }

    /// What a bot's model source is called, for replies and cards.
    pub fn source_name(&self, harness: &str, source: Option<&str>) -> String {
        match source.filter(|s| !s.is_empty()) {
            None => crate::agents::signin_label(harness).to_string(),
            Some(s) if crate::localmodels::is_local(s) => {
                format!("On this computer · {}", crate::localmodels::name_of(s))
            }
            Some(s) => self
                .db
                .accounts()
                .unwrap_or_default()
                .iter()
                .find(|a| a.id == s || a.name == s)
                .map(crate::agents::source_label)
                .unwrap_or_else(|| s.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(source: &str, kind: &str, label: &str, models: &[&str]) -> ModelGroup {
        ModelGroup {
            source: source.into(),
            kind: kind.into(),
            label: label.into(),
            models: models.iter().map(|m| crate::choices::served(m)).collect(),
        }
    }

    fn fleet() -> Vec<ModelGroup> {
        vec![
            group("", "signin", "Pi’s own sign-ins and keys", &["splash/qwen3-4b", "anthropic/claude-x"]),
            group("splash", "local", "On this computer · Splash", &["qwen3-4b"]),
            group("acct_or", "openrouter", "OpenRouter", &["qwen/qwen3-4b", "openai/gpt-x"]),
        ]
    }

    #[test]
    fn a_named_place_is_where_the_bot_runs() {
        let p = pick_in(&fleet(), Some("qwen3-4b"), Some("OpenRouter")).unwrap();
        assert_eq!((p.source.as_str(), p.model.as_deref()), ("acct_or", Some("qwen/qwen3-4b")));
        let p = pick_in(&fleet(), Some("qwen3-4b"), Some("splash")).unwrap();
        assert_eq!((p.source.as_str(), p.label.as_str()), ("splash", "On this computer · Splash"));
        let p = pick_in(&fleet(), Some("Qwen3-4B"), Some("this mac")).unwrap();
        assert_eq!(p.source, "splash");
        let p = pick_in(&fleet(), None, Some("openrouter")).unwrap();
        assert_eq!((p.source.as_str(), p.model), ("acct_or", None));
    }

    #[test]
    fn a_model_in_several_places_with_none_named_is_asked_never_picked() {
        let e = pick_in(&fleet(), Some("qwen3-4b"), None).unwrap_err();
        assert!(e.contains("several places") && e.contains("OpenRouter") && e.contains("Splash"), "{e}");
        assert!(e.contains("card_ask"), "{e}");
    }

    #[test]
    fn a_model_in_one_place_goes_there_and_unknown_names_fail() {
        let p = pick_in(&fleet(), Some("gpt-x"), None).unwrap();
        assert_eq!((p.source.as_str(), p.model.as_deref()), ("acct_or", Some("openai/gpt-x")));
        let e = pick_in(&fleet(), Some("qwen9"), Some("OpenRouter")).unwrap_err();
        assert!(e.contains("OpenRouter has no model"), "{e}");
        let e = pick_in(&fleet(), Some("x"), Some("lmstudio")).unwrap_err();
        assert!(e.contains("no model source called"), "{e}");
        let e = pick_in(&fleet(), Some("nothing-like-it"), None).unwrap_err();
        assert!(e.contains("no model source"), "{e}");
    }
}
