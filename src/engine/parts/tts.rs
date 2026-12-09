//! 听书（TTS）：MiMo TTS 请求构造 / 响应解析与朗读文本预处理。
//!
//! 移植原版 `tts/mimo`（MimoTTSRequest / MimoTTSClient.parseResponse）与
//! `TtsService` 的文本处理部分（cleanTextForTTS / splitTextIntoChunks）。
//! 全部为纯函数——网络调用与播放编排在 app 层。
//!
//! 与原版的差异：Edge TTS 引擎依赖 WebSocket + 本地声卡，沙箱内不可移植，
//! 本版仅支持 MiMo 引擎；播放端为阅读页 webview（HTML5 Audio），
//! 非原版 `javax.sound.sampled` 本地声卡。

use serde_json::{json, Value};

/// MiMo TTS v2.5 合成端点（原版 `MimoTTSConfig.DEFAULT_BASE_URL + DEFAULT_SUFFIX_URL`）。
pub const MIMO_TTS_URL: &str = "https://api.xiaomimimo.com/v1/chat/completions";

/// 非流式模式每段最大文本长度（原版 `NonStreamTTSPlayer.MAX_CHUNK_LENGTH`）。
pub const TTS_CHUNK_CHARS: usize = 200;

/// MiMo 返回的裸 PCM 参数（原版 `PCMStreamPlayer`：24000Hz、16bit、单声道、
/// **小端**——其 `BIG_ENDIAN` 常量名为误导，值为 `false`）。阅读页据此组装
/// WAV 头播放；改采样率须与页面侧常量一致。
pub const TTS_PCM_SAMPLE_RATE: u32 = 24000;

/// 预置音色模型的模型 id（原版 `MimoModel.PRESET`）。
/// voicedesign / voiceclone 两种模型本版暂不支持（对齐原版 MVP 范围）。
const MIMO_MODEL_PRESET: &str = "mimo-v2.5-tts";

/// MiMo 预置音色取值（原版 `Voice` 枚举的 value；`mimo_default` 为默认）。
pub const MIMO_VOICES: [&str; 9] =
    ["mimo_default", "冰糖", "茉莉", "苏打", "白桦", "Mia", "Chloe", "Milo", "Dean"];

/// 清理文本中的特殊字符，避免 TTS API 解析异常（原版 `TtsService.cleanTextForTTS`）。
pub fn clean_text_for_tts(text: &str) -> String {
    text.replace('\u{FEFF}', "") // BOM
        .replace('\u{200B}', "") // 零宽空格
        .replace('\u{200C}', "") // 零宽非连接符
        .replace('\u{200D}', "") // 零宽连接符
        .replace('\u{00A0}', " ") // 不换行空格 → 普通空格
        .replace('\u{2028}', "\n") // 行分隔符 → 换行
        .replace('\u{2029}', "\n\n") // 段落分隔符 → 双换行
        .trim()
        .to_owned()
}

/// 将文本按自然边界分割成多个批次（原版 `splitTextIntoChunks` +
/// `findSplitPosition`）：每段至多 `max_len` 字，分割点从边界向前找——
/// 换行/句末标点 ＞ 逗号 ＞ 空格 ＞ 强制截断。
pub fn split_text_chunks(text: &str, max_len: usize) -> Vec<String> {
    if text.is_empty() || max_len == 0 {
        return Vec::new();
    }
    // 按 char 切片天然不会切断代理对（原版按 UTF-16 char 可能切断，本版更安全）。
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_len {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + max_len).min(chars.len());
        if end < chars.len() {
            end = find_split_position(&chars, start, end);
        }
        chunks.push(chars[start..end].iter().collect());
        start = end;
    }
    chunks
}

/// 在 `[start, end)` 内从边界向前找分割点，返回分割下标（原版
/// `findSplitPosition` 的三遍扫描：句末标点 → 逗号 → 空格；找不到强制截断）。
fn find_split_position(chars: &[char], start: usize, end: usize) -> usize {
    // 第一遍：段落分隔（最高优先级）与句末标点同遍扫描，靠近边界者优先。
    let mut i = end;
    while i > start + 1 {
        i -= 1;
        if matches!(chars[i], '\n' | '。' | '？' | '！' | '.' | '?' | '!') {
            return i + 1;
        }
    }
    // 第二遍：逗号。
    let mut i = end;
    while i > start + 1 {
        i -= 1;
        if matches!(chars[i], '，' | '、' | ',') {
            return i + 1;
        }
    }
    // 第三遍：空格。
    let mut i = end;
    while i > start + 1 {
        i -= 1;
        if chars[i] == ' ' {
            return i + 1;
        }
    }
    end
}

/// 构造 MiMo 非流式合成请求体（原版 `MimoTTSRequest.toMap` 的预置音色分支：
/// assistant 消息承载朗读文本，`audio.format=pcm16`）。
/// `voice` 不在 [`MIMO_VOICES`] 内时回落默认音色（原版 `Voice.fromValue`）。
pub fn mimo_request_body(text: &str, voice: &str) -> String {
    let voice = if MIMO_VOICES.contains(&voice) { voice } else { "mimo_default" };
    json!({
        "model": MIMO_MODEL_PRESET,
        "stream": false,
        "messages": [{ "role": "assistant", "content": text }],
        "audio": { "format": "pcm16", "voice": voice },
    })
    .to_string()
}

/// 解析非流式响应，取 `choices[0].message.audio.data`（base64 编码的 PCM16，
/// 原版 `MimoTTSClient.parseResponse`）。API 错误体（`error` 字段）转为错误消息。
pub fn mimo_parse_audio(resp: &Value) -> Result<String, String> {
    let data = resp
        .pointer("/choices/0/message/audio/data")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if data.is_empty() {
        return Err(match resp.get("error") {
            Some(e) => format!("MiMo TTS: {e}"),
            None => "MiMo TTS 响应缺少音频数据".into(),
        });
    }
    Ok(data.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_strips_invisible_characters() {
        // BOM / 零宽字符移除，nbsp → 空格，行/段分隔符归一，首尾裁剪。
        assert_eq!(clean_text_for_tts("\u{FEFF}前\u{200B}\u{200C}\u{200D}后\u{00A0}末 "), "前后 末");
        assert_eq!(clean_text_for_tts("a\u{2028}b\u{2029}c"), "a\nb\n\nc");
    }

    #[test]
    fn chunks_split_at_natural_boundaries() {
        // 短文本单块返回。
        assert_eq!(split_text_chunks("短句。", 10), vec!["短句。".to_owned()]);
        // 空文本 / 零上限。
        assert!(split_text_chunks("", 10).is_empty());
        assert!(split_text_chunks("文本", 0).is_empty());

        // 句末标点边界：从边界向前找，「。」靠近 end 优先于更前的标点。
        let text = "一二三四五六七八九十。十一二三";
        let chunks = split_text_chunks(text, 12);
        assert_eq!(chunks, vec!["一二三四五六七八九十。".to_owned(), "十一二三".to_owned()]);

        // 无标点 → 强制截断。
        let text = "字".repeat(450);
        let chunks = split_text_chunks(&text, 200);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].chars().count(), 200);
        assert_eq!(chunks[1].chars().count(), 200);
        assert_eq!(chunks[2].chars().count(), 50);

        // 逗号次优先：无句末标点时在逗号处分割。
        let text = "字".repeat(199) + "，尾";
        let chunks = split_text_chunks(&text, 200);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].ends_with('，'));

        // 空格再次：仅空格可分时在空格处分割。
        let text = format!("{} world", "x".repeat(198));
        let chunks = split_text_chunks(&text, 200);
        assert_eq!(chunks.len(), 2);

        // 每块不超上限、拼回原文（代理对安全）。
        let text = "混合😀文本".repeat(80);
        let chunks = split_text_chunks(&text, 200);
        assert!(chunks.iter().all(|c| c.chars().count() <= 200));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn request_body_matches_original_shape() {
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖")).unwrap();
        assert_eq!(body["model"], "mimo-v2.5-tts");
        assert_eq!(body["stream"], false);
        assert_eq!(body["messages"][0]["role"], "assistant");
        assert_eq!(body["messages"][0]["content"], "朗读文本");
        assert_eq!(body["audio"]["format"], "pcm16");
        assert_eq!(body["audio"]["voice"], "冰糖");
        // 非法音色回落默认（原版 Voice.fromValue）。
        let body: Value = serde_json::from_str(&mimo_request_body("t", "不存在的音色")).unwrap();
        assert_eq!(body["audio"]["voice"], "mimo_default");
    }

    #[test]
    fn parse_audio_extracts_base64_or_errors() {
        let ok = json!({"choices": [{"message": {"audio": {"data": "cGNt", "format": "pcm16"}}}]});
        assert_eq!(mimo_parse_audio(&ok).unwrap(), "cGNt");
        // 缺音频数据。
        let empty = json!({"choices": [{"message": {}}]});
        assert!(mimo_parse_audio(&empty).is_err());
        // API 错误体透出。
        let err = json!({"error": "invalid api key"});
        let msg = mimo_parse_audio(&err).unwrap_err();
        assert!(msg.contains("invalid api key"), "{msg}");
    }
}