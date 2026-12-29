//! Unified offline model catalog combining Handy's `catalog.json` (transcribe.cpp)
//! and `tinyasr.json` (all 38 TinyASR INT4 models + shared runtime assets).

use once_cell::sync::Lazy;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaseCatalog {
    models: Vec<RawCatalogModel>,
    #[serde(default)]
    results: HashMap<String, RawModelResults>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TinyAsrCatalog {
    repository: String,
    revision: String,
    assets: TinyAsrCatalogAssets,
    models: Vec<RawCatalogModel>,
    #[serde(default)]
    results: HashMap<String, RawModelResults>,
}

#[derive(Deserialize)]
struct TinyAsrCatalogAssets {
    vad: RawCatalogFile,
    lid: RawCatalogFile,
    para: RawCatalogFile,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCatalogModel {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    repository: String,
    revision: String,
    family: String,
    #[serde(default)]
    languages: Vec<String>,
    capabilities: RawCaps,
    quant: String,
    role: String,
    #[serde(default)]
    curated: bool,
    files: HashMap<String, RawCatalogFile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCaps {
    streaming: bool,
    translate: bool,
    language_detection: bool,
}

#[derive(Deserialize)]
struct RawCatalogFile {
    filename: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize, Default)]
struct RawModelResults {
    #[serde(default)]
    accuracy: HashMap<String, RawAccuracyCell>,
    #[serde(default)]
    performance: RawPerformance,
}

#[derive(Deserialize)]
struct RawAccuracyCell {
    error: f64,
}

#[derive(Deserialize, Default)]
struct RawPerformance {
    accelerated: Option<f64>,
    cpu: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct AssetSpec {
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct TinyAsrAssets {
    pub repo_id: String,
    pub revision: String,
    pub vad: AssetSpec,
    pub lid: AssetSpec,
    pub para: AssetSpec,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    /// Canonical registry id: `"{repo_id}/{filename}"`.
    pub id: String,
    pub catalog_id: String,
    pub name: String,
    pub description: String,
    pub repo_id: String,
    pub revision: String,
    pub filename: String,
    pub family: String,
    pub quant: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub curated: bool,
    pub is_tinyasr: bool,
    pub languages: Vec<String>,
    pub supports_streaming: bool,
    pub supports_translation: bool,
    pub supports_language_detection: bool,
    pub accuracy_by_lang: HashMap<String, f64>,
    /// Real-time factor (higher = faster).
    pub rtf_accelerated: Option<f64>,
    pub rtf_cpu: Option<f64>,
}

impl CatalogEntry {
    pub fn size_mb(&self) -> u64 {
        (self.size_bytes + 512 * 1024) / (1024 * 1024)
    }

    pub fn supports_language(&self, lang: &str) -> bool {
        let target = canonical_language_code(lang);
        self.languages
            .iter()
            .any(|l| canonical_language_code(l) == target)
    }

    /// Average error % across the requested languages when all are supported & measured.
    pub fn error_for_languages(&self, langs: &[String]) -> Option<f64> {
        if langs.is_empty() {
            return self.accuracy_by_lang.get("en").copied().or_else(|| {
                let vals: Vec<f64> = self.accuracy_by_lang.values().copied().collect();
                if vals.is_empty() {
                    None
                } else {
                    Some(vals.iter().sum::<f64>() / vals.len() as f64)
                }
            });
        }
        let mut sum_log = 0.0;
        let mut count = 0usize;
        for l in langs {
            if !self.supports_language(l) {
                return None;
            }
            let code = canonical_language_code(l);
            if let Some(&err) = self.accuracy_by_lang.get(code) {
                sum_log += err.max(0.5).ln();
                count += 1;
            }
        }
        if count == 0 {
            None
        } else {
            Some((sum_log / count as f64).exp())
        }
    }

    /// Grade letter ("A+", "A", "B+", "B", "C", "D", "F") from error %.
    pub fn grade_for(&self, lang: &str) -> (&'static str, GradeKind) {
        if !self.supports_language(lang) {
            return ("—", GradeKind::Unsupported);
        }
        let code = canonical_language_code(lang);
        match self.accuracy_by_lang.get(code).copied() {
            Some(err) => error_to_grade(err),
            None => ("?", GradeKind::Unknown),
        }
    }

    /// 1..=4 speed bars (4 = fastest).
    pub fn speed_bars(&self) -> u8 {
        let rtf = self.rtf_accelerated.or(self.rtf_cpu).unwrap_or(1.0);
        if rtf >= 25.0 {
            4
        } else if rtf >= 10.0 {
            3
        } else if rtf >= 4.0 {
            2
        } else {
            1
        }
    }

    pub fn download_url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo_id, self.revision, self.filename
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradeKind {
    A,
    B,
    C,
    D,
    F,
    Unknown,
    Unsupported,
}

pub fn error_to_grade(error: f64) -> (&'static str, GradeKind) {
    if error <= 3.5 {
        ("A+", GradeKind::A)
    } else if error <= 6.5 {
        ("A", GradeKind::A)
    } else if error <= 9.0 {
        ("B+", GradeKind::B)
    } else if error <= 13.0 {
        ("B", GradeKind::B)
    } else if error <= 20.0 {
        ("C", GradeKind::C)
    } else if error <= 30.0 {
        ("D", GradeKind::D)
    } else {
        ("F", GradeKind::F)
    }
}

pub fn canonical_language_code(lang: &str) -> &str {
    let base = lang.split(&['-', '_'][..]).next().unwrap_or(lang);
    match base {
        "no" | "NO" => "nb",
        "tl" => "fil",
        "iw" => "he",
        "jw" => "jv",
        other => other,
    }
}

pub fn is_tinyasr_filename(filename: &str) -> bool {
    filename.ends_with(".tzf.gz") || filename.ends_with(".tzf")
}

pub fn language_display_name(code: &str) -> &'static str {
    match canonical_language_code(code) {
        "auto" => "Auto",
        "en" => "English",
        "ru" => "Русский",
        "uk" => "Українська",
        "de" => "Deutsch",
        "fr" => "Français",
        "es" => "Español",
        "it" => "Italiano",
        "pt" => "Português",
        "zh" => "中文",
        "yue" => "粵語",
        "ja" => "日本語",
        "ko" => "한국어",
        "ar" => "العربية",
        "hi" => "हिन्दी",
        "pl" => "Polski",
        "nl" => "Nederlands",
        "sv" => "Svenska",
        "nb" => "Norsk",
        "nn" => "Nynorsk",
        "da" => "Dansk",
        "fi" => "Suomi",
        "tr" => "Türkçe",
        "vi" => "Tiếng Việt",
        "th" => "ไทย",
        "id" => "Indonesia",
        "ms" => "Melayu",
        "he" => "עברית",
        "fa" => "فارسی",
        "cs" => "Čeština",
        "sk" => "Slovenčina",
        "ro" => "Română",
        "hu" => "Magyar",
        "el" => "Ελληνικά",
        "bg" => "Български",
        "sr" => "Српски",
        "hr" => "Hrvatski",
        "sl" => "Slovenščina",
        "bs" => "Bosanski",
        "mk" => "Македонски",
        "be" => "Беларуская",
        "kk" => "Қазақша",
        "uz" => "Oʻzbek",
        "ka" => "ქართული",
        "hy" => "Հայերեն",
        "az" => "Azərbaycanca",
        "lt" => "Lietuvių",
        "lv" => "Latviešu",
        "et" => "Eesti",
        "is" => "Íslenska",
        "af" => "Afrikaans",
        "sq" => "Shqip",
        "bn" => "বাংলা",
        "ur" => "اردو",
        "ta" => "தமிழ்",
        "te" => "తెలుగు",
        "kn" => "ಕನ್ನಡ",
        "ml" => "മലയാളം",
        "mr" => "मराठी",
        "gu" => "ગુજરાતી",
        "pa" => "ਪੰਜਾਬੀ",
        "km" => "ខ្មែរ",
        "lo" => "ລາວ",
        "my" => "မြန်မာ",
        "mn" => "Монгол",
        "ky" => "Кыргызча",
        "tg" => "Тоҷикӣ",
        "tk" => "Türkmen",
        "tt" => "Татар",
        "ba" => "Башҡорт",
        "ku" => "Kurdî",
        "am" => "አማርኛ",
        "si" => "සිංහල",
        "or" => "ଓଡ଼ିଆ",
        "as" => "অসমীয়া",
        "fil" => "Filipino",
        _ => "Other",
    }
}

pub const POPULAR_LANGUAGES: &[&str] = &[
    "en", "ru", "uk", "de", "fr", "es", "it", "pt", "pl", "zh", "ja", "ko", "ar", "tr", "nl", "sv",
    "nb", "cs", "vi", "hi", "id", "be", "ka", "kk", "uz", "he", "fa", "th", "el", "ro", "hu", "fi",
];

static TINYASR_DATA: Lazy<TinyAsrCatalog> = Lazy::new(|| {
    serde_json::from_str(include_str!("../../src-tauri/src/catalog/tinyasr.json"))
        .expect("valid tinyasr.json")
});

pub static TINYASR_ASSETS: Lazy<TinyAsrAssets> = Lazy::new(|| {
    let map = |f: &RawCatalogFile| AssetSpec {
        filename: f.filename.clone(),
        size_bytes: f.size,
        sha256: f.sha256.clone(),
    };
    TinyAsrAssets {
        repo_id: TINYASR_DATA.repository.clone(),
        revision: TINYASR_DATA.revision.clone(),
        vad: map(&TINYASR_DATA.assets.vad),
        lid: map(&TINYASR_DATA.assets.lid),
        para: map(&TINYASR_DATA.assets.para),
    }
});

pub static ALL_MODELS: Lazy<Vec<CatalogEntry>> = Lazy::new(|| {
    let base: BaseCatalog =
        serde_json::from_str(include_str!("../../src-tauri/src/catalog/catalog.json"))
            .expect("valid catalog.json");

    let mut entries = Vec::new();
    let convert = |m: &RawCatalogModel,
                   results: &HashMap<String, RawModelResults>,
                   is_tinyasr: bool|
     -> Option<CatalogEntry> {
        if m.role != "asr" {
            return None;
        }
        let file = m.files.get(&m.quant)?;
        if !is_tinyasr && file.filename.contains('/') {
            return None;
        }
        let res = results.get(&m.id);
        let accuracy_by_lang = res
            .map(|r| {
                r.accuracy
                    .iter()
                    .map(|(k, v)| (k.clone(), v.error))
                    .collect()
            })
            .unwrap_or_default();
        let desc = if m.description.is_empty() {
            format!("{} speech-to-text model.", m.name)
        } else {
            m.description.clone()
        };
        Some(CatalogEntry {
            id: format!("{}/{}", m.repository, file.filename),
            catalog_id: m.id.clone(),
            name: m.name.clone(),
            description: desc,
            repo_id: m.repository.clone(),
            revision: m.revision.clone(),
            filename: file.filename.clone(),
            family: m.family.clone(),
            quant: m.quant.clone(),
            size_bytes: file.size,
            sha256: file.sha256.clone(),
            curated: m.curated,
            is_tinyasr,
            languages: m.languages.clone(),
            supports_streaming: m.capabilities.streaming,
            supports_translation: m.capabilities.translate,
            supports_language_detection: m.capabilities.language_detection,
            accuracy_by_lang,
            rtf_accelerated: res.and_then(|r| r.performance.accelerated),
            rtf_cpu: res.and_then(|r| r.performance.cpu),
        })
    };

    // TinyASR curated models first when browsing, alongside Handy curated models.
    for m in &TINYASR_DATA.models {
        if let Some(entry) = convert(m, &TINYASR_DATA.results, true) {
            entries.push(entry);
        }
    }
    for m in &base.models {
        if let Some(entry) = convert(m, &base.results, false) {
            entries.push(entry);
        }
    }
    entries
});

pub fn find_by_id(id: &str) -> Option<&'static CatalogEntry> {
    ALL_MODELS.iter().find(|m| m.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_includes_all_38_tinyasr_and_handy_models() {
        let tiny_count = ALL_MODELS.iter().filter(|m| m.is_tinyasr).count();
        assert_eq!(tiny_count, 38, "expected all 38 TinyASR models");
        assert!(ALL_MODELS.len() >= 60, "expected 60+ combined models");

        let en_ru_uk = find_by_id("TelegramMessenger/TinyASR/models/en-ru-uk.tzf.gz")
            .expect("en-ru-uk model present");
        assert!(en_ru_uk.supports_streaming);
        assert!(en_ru_uk.supports_language_detection);
        assert!(en_ru_uk
            .error_for_languages(&["en".into(), "ru".into()])
            .is_some());
    }
}
