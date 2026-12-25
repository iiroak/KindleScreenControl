// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Es,
    En,
}

impl Default for Language {
    fn default() -> Self {
        detect_system_language()
    }
}

impl Language {
    pub fn as_toml(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }

    pub fn is_en(self) -> bool {
        self == Self::En
    }

    pub fn tr<'a>(self, es: &'a str, en: &'a str) -> &'a str {
        if self.is_en() { en } else { es }
    }

    pub fn from_str_value(s: &str) -> Result<Self, String> {
        let lower = s.trim().to_ascii_lowercase();
        if lower == "es" || lower.starts_with("es_") || lower.starts_with("es-") {
            Ok(Self::Es)
        } else if lower == "en" || lower.starts_with("en_") || lower.starts_with("en-") {
            Ok(Self::En)
        } else {
            Err(format!("Idioma inválido / Invalid language: {s}"))
        }
    }
}

fn detect_system_language() -> Language {
    if let Ok(raw) = fs::read_to_string("/var/local/system/locale")
        && let Some(lang) = parse_locale_hint(&raw)
    {
        return lang;
    }
    if let Ok(lang_env) = std::env::var("LANG")
        && let Some(lang) = parse_locale_hint(&lang_env)
    {
        return lang;
    }
    Language::Es
}

fn parse_locale_hint(raw: &str) -> Option<Language> {
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let value = if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if matches!(key, "LANG" | "LC_ALL" | "LC_MESSAGES") {
                v.trim().trim_matches('"').trim_matches('\'')
            } else {
                continue;
            }
        } else {
            trimmed
        };
        let lower = value.to_ascii_lowercase();
        if lower.starts_with("en") {
            return Some(Language::En);
        }
        if lower.starts_with("es") {
            return Some(Language::Es);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BindMode {
    #[default]
    Lan,
    Local,
}

impl BindMode {
    pub fn as_toml(self) -> &'static str {
        match self {
            Self::Lan => "lan",
            Self::Local => "local",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::Lan, Language::Es) => "Red local (Wi-Fi)",
            (Self::Lan, Language::En) => "Local network (Wi-Fi)",
            (Self::Local, Language::Es) => "Solo local (127.0.0.1)",
            (Self::Local, Language::En) => "Local only (127.0.0.1)",
        }
    }

    pub fn from_str_value(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lan" | "0.0.0.0" | "wifi" => Ok(Self::Lan),
            "local" | "127.0.0.1" | "localhost" => Ok(Self::Local),
            other => Err(format!("Modo de red inválido: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotateMode {
    #[default]
    Auto,
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl RotateMode {
    pub fn as_toml(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Deg0 => "0",
            Self::Deg90 => "90",
            Self::Deg180 => "180",
            Self::Deg270 => "270",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::Auto, Language::Es) => "Automática",
            (Self::Auto, Language::En) => "Automatic",
            (Self::Deg0, _) => "0°",
            (Self::Deg90, _) => "90°",
            (Self::Deg180, _) => "180°",
            (Self::Deg270, _) => "270°",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Deg0,
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Auto,
        }
    }

    pub fn from_str_value(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "" => Ok(Self::Auto),
            "0" => Ok(Self::Deg0),
            "90" => Ok(Self::Deg90),
            "180" => Ok(Self::Deg180),
            "270" => Ok(Self::Deg270),
            other => Err(format!("Rotación inválida: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KscConfig {
    pub port: u16,
    pub bind_mode: BindMode,
    pub rotate: RotateMode,
    pub auth_enabled: bool,
    pub token: String,
    pub language: Language,
}

impl Default for KscConfig {
    fn default() -> Self {
        Self {
            port: 6789,
            bind_mode: BindMode::Lan,
            rotate: RotateMode::Auto,
            auth_enabled: false,
            token: String::new(),
            language: Language::default(),
        }
    }
}

impl KscConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.port == 0 {
            return Err("El puerto debe estar entre 1 y 65535.".to_string());
        }
        if self.auth_enabled && self.token.trim().is_empty() {
            return Err(
                "El código de acceso no puede estar vacío si la autenticación está activa."
                    .to_string(),
            );
        }
        if self.token.chars().any(|c| c.is_control()) {
            return Err("El código contiene caracteres no válidos.".to_string());
        }
        Ok(())
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# Configuración de KindleScreenControl (generada por ksc-ui)\n\
             port = {}\n\
             bind_mode = \"{}\"\n\
             rotate = \"{}\"\n\
             auth_enabled = {}\n\
             token = \"{}\"\n\
             language = \"{}\"\n",
            self.port,
            self.bind_mode.as_toml(),
            self.rotate.as_toml(),
            if self.auth_enabled { "true" } else { "false" },
            escape_toml_string(&self.token),
            self.language.as_toml(),
        )
    }

    pub fn from_toml(content: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        for (idx, raw_line) in content.lines().enumerate() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                return Err(format!(
                    "Línea {} inválida en config.toml: {raw_line}",
                    idx + 1
                ));
            };
            let key = raw_key.trim();
            let val = raw_val.trim();
            match key {
                "port" => {
                    let parsed: u16 = val
                        .parse()
                        .map_err(|_| format!("Puerto inválido en línea {}: {val}", idx + 1))?;
                    if parsed == 0 {
                        return Err(format!("Puerto fuera de rango en línea {}: {val}", idx + 1));
                    }
                    cfg.port = parsed;
                }
                "bind_mode" => {
                    let s = parse_toml_string_or_bare(val)?;
                    cfg.bind_mode = BindMode::from_str_value(&s)?;
                }
                "rotate" => {
                    let s = parse_toml_string_or_bare(val)?;
                    cfg.rotate = RotateMode::from_str_value(&s)?;
                }
                "auth_enabled" => match val.to_ascii_lowercase().as_str() {
                    "true" => cfg.auth_enabled = true,
                    "false" => cfg.auth_enabled = false,
                    _ => {
                        return Err(format!(
                            "Valor booleano inválido en línea {}: {val}",
                            idx + 1
                        ));
                    }
                },
                "token" => {
                    cfg.token = parse_toml_string_or_bare(val)?;
                }
                "language" => {
                    let s = parse_toml_string_or_bare(val)?;
                    cfg.language = Language::from_str_value(&s)?;
                }
                _ => {
                    // Ignore unknown keys for forward compatibility.
                }
            }
        }
        cfg.validate()?;
        Ok(cfg)
    }
}

pub fn load_config(path: &Path) -> Result<KscConfig, String> {
    if !path.exists() {
        return Ok(KscConfig::default());
    }
    let content =
        fs::read_to_string(path).map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
    KscConfig::from_toml(&content)
}

pub fn save_config(path: &Path, cfg: &KscConfig) -> Result<(), String> {
    cfg.validate()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("No se pudo crear {}: {e}", parent.display()))?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config.toml"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);

    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);

    let mut file = opts
        .open(&tmp_path)
        .map_err(|e| format!("No se pudo escribir {}: {e}", tmp_path.display()))?;
    if let Err(e) = file
        .write_all(cfg.to_toml().as_bytes())
        .and_then(|()| file.sync_all())
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Error al guardar configuración: {e}"));
    }
    drop(file);

    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("No se pudo reemplazar {}: {e}", path.display())
    })
}

/// Generates an easy-to-type E-Ink access code like `ABCD-EFGH`
/// using an unambiguous 32-character alphabet (no 0/O/1/I, 2^40 entropy).
pub fn generate_token() -> Result<String, String> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 8];
    let mut urandom =
        File::open("/dev/urandom").map_err(|e| format!("No se pudo abrir /dev/urandom: {e}"))?;
    urandom
        .read_exact(&mut bytes)
        .map_err(|e| format!("No se pudo leer entropía del sistema: {e}"))?;

    let mut out = String::with_capacity(9);
    for (idx, b) in bytes.iter().enumerate() {
        if idx == 4 {
            out.push('-');
        }
        out.push(ALPHABET[(b & 31) as usize] as char);
    }
    Ok(out)
}

fn escape_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return &line[..idx];
        }
    }
    line
}

fn parse_toml_string_or_bare(val: &str) -> Result<String, String> {
    if let Some(inner) = val.strip_prefix('"') {
        let Some(content) = inner.strip_suffix('"') else {
            return Err(format!("Cadena sin comilla de cierre: {val}"));
        };
        let mut out = String::with_capacity(content.len());
        let mut chars = content.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => return Err(format!("Escape no soportado: \\{other}")),
                    None => return Err(format!("Escape incompleto en cadena: {val}")),
                }
            } else {
                out.push(ch);
            }
        }
        Ok(out)
    } else if let Some(inner) = val.strip_prefix('\'') {
        let Some(content) = inner.strip_suffix('\'') else {
            return Err(format!("Cadena sin comilla simple de cierre: {val}"));
        };
        Ok(content.to_string())
    } else {
        Ok(val.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("ksc-ui-cfg-{label}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn roundtrip_toml_and_save_load() {
        let dir = unique_temp_dir("roundtrip");
        let path = dir.join("config.toml");
        let cfg = KscConfig {
            port: 8080,
            bind_mode: BindMode::Local,
            rotate: RotateMode::Deg270,
            auth_enabled: true,
            token: "ABCD-WXYZ".to_string(),
            language: Language::En,
        };

        save_config(&path, &cfg).expect("save should succeed");
        let loaded = load_config(&path).expect("load should succeed");
        assert_eq!(loaded, cfg);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_returns_defaults() {
        let dir = unique_temp_dir("missing");
        let loaded = load_config(&dir.join("does-not-exist.toml")).expect("defaults");
        assert_eq!(loaded, KscConfig::default());
    }

    #[test]
    fn rejects_invalid_port_and_enums() {
        assert!(KscConfig::from_toml("port = 0\n").is_err());
        assert!(KscConfig::from_toml("port = 99999\n").is_err());
        assert!(KscConfig::from_toml("bind_mode = \"invalid\"\n").is_err());
        assert!(KscConfig::from_toml("rotate = \"45\"\n").is_err());
        assert!(KscConfig::from_toml("auth_enabled = maybe\n").is_err());
        assert!(KscConfig::from_toml("language = \"fr\"\n").is_err());
    }

    #[test]
    fn handles_comments_and_unknown_keys() {
        let input = "\
            # header comment\n\
            port = 8888 # inline\n\
            bind_mode = \"lan\"\n\
            rotate = \"90\"\n\
            auth_enabled = false\n\
            token = \"abc#def\" # hash inside quotes\n\
            language = \"en_US.UTF-8\"\n\
            future_key = 42\n\
        ";
        let cfg = KscConfig::from_toml(input).expect("valid config");
        assert_eq!(cfg.port, 8888);
        assert_eq!(cfg.bind_mode, BindMode::Lan);
        assert_eq!(cfg.rotate, RotateMode::Deg90);
        assert!(!cfg.auth_enabled);
        assert_eq!(cfg.token, "abc#def");
        assert_eq!(cfg.language, Language::En);
    }

    #[test]
    fn generate_token_has_expected_format() {
        let t1 = generate_token().expect("token 1");
        let t2 = generate_token().expect("token 2");
        assert_eq!(t1.len(), 9);
        assert_eq!(t1.as_bytes()[4], b'-');
        assert!(
            t1.chars()
                .all(|c| c == '-' || matches!(c, 'A'..='Z' | '2'..='9'))
        );
        assert!(!t1.contains('0') && !t1.contains('O') && !t1.contains('1') && !t1.contains('I'));
        assert_ne!(t1, t2);
    }

    #[test]
    fn rotate_mode_cycles_full_loop() {
        let mut r = RotateMode::Auto;
        for expected in [
            RotateMode::Deg0,
            RotateMode::Deg90,
            RotateMode::Deg180,
            RotateMode::Deg270,
            RotateMode::Auto,
        ] {
            r = r.next();
            assert_eq!(r, expected);
        }
    }

    #[test]
    fn parse_locale_hint_supports_es_and_en() {
        assert_eq!(parse_locale_hint("en_US.UTF-8"), Some(Language::En));
        assert_eq!(parse_locale_hint("es_ES.UTF-8"), Some(Language::Es));
        assert_eq!(
            parse_locale_hint("LANG=\"en_GB.utf8\"\n"),
            Some(Language::En)
        );
        assert_eq!(parse_locale_hint("LC_ALL=es_CL.utf8"), Some(Language::Es));
        assert_eq!(parse_locale_hint("fr_FR.UTF-8"), None);
    }

    #[test]
    fn validates_auth_token_and_unclosed_single_quote() {
        assert!(KscConfig::from_toml("auth_enabled = true\ntoken = \"\"\n").is_err());
        assert!(KscConfig::from_toml("token = 'abc\n").is_err());
    }
}
