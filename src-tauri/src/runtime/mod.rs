//! Runtime process management used by the bundled llama.cpp server.

use serde::{Deserialize, Serialize};

pub mod gpu;
pub mod lm_studio;
pub mod process_supervisor;
pub mod strata;

/// KV-cache precision requested by the user.
///
/// `Auto` is resolved to a concrete precision before the runtime is launched;
/// the resolved value is what gets reported in status and passed to llama.cpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KvCacheMode {
    Auto,
    F16,
    Q8_0,
    Q4_0,
}

impl KvCacheMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::F16 => "f16",
            Self::Q8_0 => "q8_0",
            Self::Q4_0 => "q4_0",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "f16" => Some(Self::F16),
            "q8_0" => Some(Self::Q8_0),
            "q4_0" => Some(Self::Q4_0),
            _ => None,
        }
    }

    /// llama.cpp cache type name, or `None` for the f16 default.
    pub fn cache_type(self) -> Option<&'static str> {
        match self {
            Self::Auto | Self::F16 => None,
            Self::Q8_0 => Some("q8_0"),
            Self::Q4_0 => Some("q4_0"),
        }
    }

    pub fn requires_flash_attention(self) -> bool {
        matches!(self, Self::Q8_0 | Self::Q4_0)
    }
}

/// How llama.cpp loads model weights.
///
/// `None` reads weights directly into their CPU/GPU buffers and avoids the
/// Windows file-page cache, which prevents sustained SSD reads during
/// inference. `Mmap` uses memory-mapped files: lower initial RAM use, but the
/// OS can page weights back from disk under memory pressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadMode {
    Mmap,
    None,
}

impl LoadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mmap => "mmap",
            Self::None => "none",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_kv_cache_modes() {
        for mode in [
            KvCacheMode::Auto,
            KvCacheMode::F16,
            KvCacheMode::Q8_0,
            KvCacheMode::Q4_0,
        ] {
            assert_eq!(KvCacheMode::parse(mode.as_str()), Some(mode));
            assert_eq!(
                serde_json::to_string(&mode).unwrap(),
                format!("\"{}\"", mode.as_str())
            );
        }
        assert_eq!(KvCacheMode::parse("q5_1"), None);
    }

    #[test]
    fn serializes_load_modes() {
        assert_eq!(LoadMode::Mmap.as_str(), "mmap");
        assert_eq!(LoadMode::None.as_str(), "none");
        assert_eq!(serde_json::to_string(&LoadMode::None).unwrap(), "\"none\"");
    }

    #[test]
    fn only_quantized_kv_cache_modes_require_flash_attention() {
        assert!(!KvCacheMode::F16.requires_flash_attention());
        assert!(KvCacheMode::Q8_0.requires_flash_attention());
        assert!(KvCacheMode::Q4_0.requires_flash_attention());
    }
}
