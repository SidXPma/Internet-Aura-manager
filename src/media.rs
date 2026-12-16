use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Mp4,
    Mkv,
    Webm,
    Mp3,
    Flac,
    Wav,
    Aac,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Wav => "wav",
            Self::Aac => "m4a",
        }
    }
    pub fn audio(self) -> bool {
        matches!(self, Self::Mp3 | Self::Flac | Self::Wav | Self::Aac)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    pub format: Format,
    pub subtitles: Vec<String>,
    pub embed: bool,
    pub thumbnail: bool,
    pub metadata: bool,
    pub audio_language: String,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub live_seconds: Option<u32>,
}
pub fn language(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && s != "all"
}
impl Options {
    pub fn audio_languages(&self) -> impl Iterator<Item = &str> {
        self.audio_language
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.subtitles.len() <= 12 && self.subtitles.iter().all(|s| language(s)),
            "Enter up to twelve subtitle language codes, such as en or pt-BR."
        );
        ensure!(
            self.subtitles
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == self.subtitles.len(),
            "List each subtitle language once."
        );
        let languages: Vec<_> = self.audio_languages().collect();
        ensure!(
            languages.len() <= 6 && languages.iter().all(|s| language(s)),
            "Enter up to six valid audio language codes."
        );
        ensure!(
            languages
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == languages.len(),
            "List each audio language once."
        );
        ensure!(
            languages.len() < 2 || matches!(self.format, Format::Mp4 | Format::Mkv),
            "Select MP4 or MKV to keep multiple audio tracks."
        );
        ensure!(
            !self.embed
                || (!self.subtitles.is_empty() && matches!(self.format, Format::Mp4 | Format::Mkv)),
            "Embedding subtitles requires MP4 or MKV and at least one language code."
        );
        if let Some(end) = self.end {
            ensure!(
                end > self.start.unwrap_or(0) && end <= 7 * 24 * 3600,
                "Enter an end time after the start, in seconds."
            );
        }
        ensure!(
            self.start.is_none() || self.end.is_some(),
            "Enter an end time for the clip."
        );
        ensure!(
            self.end.is_none() || self.subtitles.is_empty(),
            "Download subtitles with the full video. Clipping does not retime captions."
        );
        if let Some(seconds) = self.live_seconds {
            ensure!(
                (5..=14400).contains(&seconds)
                    && self.end.is_none()
                    && self.subtitles.is_empty()
                    && self.audio_language.is_empty(),
                "Record for 5 to 14,400 seconds. Clips, subtitle requests and audio track selection require a published video."
            );
        }
        Ok(())
    }
    pub fn bundle(&self) -> bool {
        self.thumbnail || self.metadata || (!self.subtitles.is_empty() && !self.embed)
    }
    pub fn extension(&self) -> &'static str {
        if self.bundle() {
            "zip"
        } else {
            self.format.ext()
        }
    }
}
