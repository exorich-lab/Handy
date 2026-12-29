//! Text cleanup (custom words, filler removal, Chinese script conversion) and
//! LLM post-processing (OpenAI, OpenRouter, Anthropic, Groq, Cerebras, Ollama, Custom).

use crate::settings::{AppSettings, ChineseScript};
use anyhow::Result;
use ferrous_opencc::{config::BuiltinConfig, OpenCC};
use regex::Regex;
use serde_json::json;
use std::time::Duration;

const FILLERS_EN: &[&str] = &["um", "uh", "erm", "hmm", "uhh", "umm"];

/// Apply deterministic local text cleanups (custom words, fillers, Chinese script, trailing space).
pub fn clean_transcript(text: &str, settings: &AppSettings) -> String {
    let mut out = text.trim().to_string();
    if out.is_empty() {
        return out;
    }
    if settings.filler_word_removal_enabled {
        out = remove_fillers(&out);
    }
    if !settings.custom_words.is_empty() {
        out = apply_custom_words(&out, &settings.custom_words);
    }
    out = match settings.chinese_script {
        ChineseScript::Simplified => OpenCC::from_config(BuiltinConfig::T2s)
            .map(|cc| cc.convert(&out))
            .unwrap_or(out),
        ChineseScript::Traditional => OpenCC::from_config(BuiltinConfig::S2t)
            .map(|cc| cc.convert(&out))
            .unwrap_or(out),
        ChineseScript::Auto => out,
    };
    if settings.append_trailing_space && !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn remove_fillers(text: &str) -> String {
    let pat = format!(r"(?i)\b(?:{})\b[,\s]*", FILLERS_EN.join("|"));
    let Ok(re) = Regex::new(&pat) else {
        return text.to_string();
    };
    let cleaned = re.replace_all(text, "");
    let spaces = Regex::new(r" {2,}").unwrap();
    spaces.replace_all(cleaned.trim(), " ").to_string()
}

fn apply_custom_words(text: &str, custom_words: &[String]) -> String {
    let mut words: Vec<String> = text.split_whitespace().map(String::from).collect();
    for word in &mut words {
        let trimmed = word.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        let mut best: Option<(&str, f64)> = None;
        for cw in custom_words {
            let cw_trim = cw.trim();
            if cw_trim.is_empty() || cw_trim.contains(' ') {
                continue;
            }
            let sim = strsim::jaro_winkler(&lower, &cw_trim.to_lowercase());
            if sim >= 0.88 && best.is_none_or(|(_, s)| sim > s) {
                best = Some((cw_trim, sim));
            }
        }
        if let Some((replacement, _)) = best {
            *word = word.replacen(trimmed, replacement, 1);
        }
    }
    words.join(" ")
}

/// Call the configured LLM provider to polish `transcript`.
pub async fn run_llm_post_process(
    settings: &AppSettings,
    transcript: &str,
) -> Result<(String, String)> {
    let provider = settings
        .active_provider()
        .ok_or_else(|| anyhow::anyhow!("No post-processing provider configured"))?;
    let prompt_obj = settings
        .active_prompt()
        .ok_or_else(|| anyhow::anyhow!("No post-processing prompt selected"))?;
    let api_key = settings
        .post_process_api_keys
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();
    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    if model.trim().is_empty() {
        anyhow::bail!("No model configured for {}", provider.label);
    }
    if provider.id != "ollama" && provider.id != "custom" && api_key.trim().is_empty() {
        anyhow::bail!("API key missing for {}", provider.label);
    }

    let user_prompt = if prompt_obj.prompt.contains("${output}") {
        prompt_obj.prompt.replace("${output}", transcript)
    } else {
        format!("{}\n\n{}", prompt_obj.prompt, transcript)
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let base = provider.base_url.trim_end_matches('/');

    let text = if provider.id == "anthropic" {
        let resp = client
            .post(format!("{base}/messages"))
            .header("x-api-key", api_key.trim())
            .header("anthropic-version", "2023-06-01")
            .json(&json!({
                "model": model,
                "max_tokens": 2048,
                "messages": [{ "role": "user", "content": user_prompt }]
            }))
            .send()
            .await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await?;
        if !status.is_success() {
            anyhow::bail!("Anthropic HTTP {status}: {body}");
        }
        body["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string()
    } else {
        let mut req = client
            .post(format!("{base}/chat/completions"))
            .json(&json!({
                "model": model,
                "messages": [{ "role": "user", "content": user_prompt }],
                "temperature": 0.2
            }));
        if !api_key.trim().is_empty() {
            req = req.bearer_auth(api_key.trim());
        }
        let resp = req.send().await?;
        let status = resp.status();
        let body: serde_json::Value = resp.json().await?;
        if !status.is_success() {
            anyhow::bail!("{} HTTP {status}: {body}", provider.label);
        }
        body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    // Strip optional `<think>...</think>` blocks from reasoning models.
    let cleaned = if let Some(end) = text.find("</think>") {
        text[end + "</think>".len()..].trim().to_string()
    } else {
        text
    };
    if cleaned.is_empty() {
        anyhow::bail!("LLM returned empty text");
    }
    Ok((cleaned, prompt_obj.prompt.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filler_and_custom_word_cleanup_work() {
        let out = apply_custom_words(
            "Testing handi and tinyazr today.",
            &["Handy".into(), "TinyASR".into()],
        );
        assert!(out.contains("Handy"));
        assert!(out.contains("TinyASR"));

        let cleaned = remove_fillers("Uh, hello, um world!");
        assert_eq!(cleaned, "hello, world!");
    }
}
