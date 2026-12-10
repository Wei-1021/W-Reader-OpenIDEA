//! 听书（TTS）：MiMo TTS 请求构造 / 响应解析与朗读文本预处理。
//!
//! 移植原版 `tts/mimo`（MimoTTSRequest / MimoTTSClient.parseResponse）与
//! `TtsService` 的文本处理部分（cleanTextForTTS / splitTextIntoChunks /
//! 风格控制分支）。全部为纯函数——网络调用与播放编排在 app 层。
//!
//! 风格控制（阶段 2B，原版 `MimoTTSRequest` 构造器族 + `TtsService.
//! synthesizeAndPlayWithStyleControl` 分支）三形态：预置音色 + 音频标签
//! `(风格)` 包裹 / 预置音色 + 自然语言指令（user 消息）/ VoiceDesign
//! 模型（音色描述作 user 消息、不带 voice 参数）。
//!
//! 与原版的差异：播放端为阅读页 webview（HTML5 Audio），非原版
//! `javax.sound.sampled` 本地声卡；合成逐块同步、无原版后台线程。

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
const MIMO_MODEL_PRESET: &str = "mimo-v2.5-tts";
/// VoiceDesign 模型的模型 id（原版 `MimoModel.VOICE_DESIGN`）：以文本描述
/// 合成音色。voiceclone 模型未提供——原版自己即标「暂未支持」。
const MIMO_MODEL_VOICE_DESIGN: &str = "mimo-v2.5-tts-voicedesign";

/// MiMo 风格默认值：不包裹/不带指令（原版 `applyStyleTag` 与
/// `synthesizeAndPlayWithStyleControl` 均检查「默认」）。
pub const MIMO_STYLE_DEFAULT: &str = "默认";

/// MiMo 语音风格标签表（原版 `tts/mimo/enums/VoiceStyle` 枚举 48 值）。
/// 设置页 enum 直接存标签文本——包裹时原样前缀 `(标签)` 到正文前。
pub const MIMO_STYLE_TAGS: [&str; 48] = [
    "开心", "悲伤", "愤怒", "恐惧", "惊讶", "兴奋", "委屈", "平静", "冷漠",
    "怅然", "欣慰", "无奈", "愧疚", "释然", "嫉妒", "厌倦", "忐忑", "动情",
    "温柔", "高冷", "活泼", "严肃", "慵懒", "俏皮", "深沉", "干练", "凌厉",
    "磁性", "醇厚", "清亮", "空灵", "稚嫩", "苍老", "甜美", "沙哑", "醇雅",
    "夹子音", "御姐音", "正太音", "大叔音", "湾湾腔",
    "东北话", "四川话", "河南话", "粤语",
    "孙悟空", "林黛玉",
    "唱歌",
];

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

/// 文本是否已以风格标签字符开头（原版 `VoiceStyle.hasStyleTag`：
/// `(` `（` `[` `【`）——已带标签时不再重复包裹。
pub fn has_style_tag(text: &str) -> bool {
    matches!(text.chars().next(), Some('(') | Some('（') | Some('[') | Some('【'))
}

/// MiMo 合成风格选项（原版 `MimoTTSRequest` 构造器族 + `TtsService.
/// synthesizeAndPlayWithStyleControl` 分支的三形态）：
/// - 预置音色 + 音频标签：[`Self::style_tag`] 有效（非空且 ≠ 默认）且正文
///   未带标签 → 前缀 `(标签)`（原版 `applyStyleTag`/`wrapCustomText`）；
/// - 预置音色 + 自然语言指令：[`Self::instruction`] 有效（非空且 ≠ 默认）
///   → 置于正文前的 `user` 消息（原版 `ofPresetWithInstruction`）；正文
///   不包裹标签——标签与指令互斥，由 app 层保证；
/// - VoiceDesign（[`Self::voicedesign`]）：模型换 `-voicedesign`、音色描述
///   作 `user` 消息、**audio 不带 `voice` 参数**（原版播放器 voicedesign
///   分支 `.voice(null)`，`toMap` 对 null 省略该键）。
pub struct MimoStyleOpts<'a> {
    /// 是否使用 VoiceDesign 模型（音色描述须非空——app 层启动时校验）。
    pub voicedesign: bool,
    /// 音频标签控制的风格标签（VoiceDesign 模式忽略）。
    pub style_tag: &'a str,
    /// 自然语言风格指令 / 音色描述（音频标签模式忽略）。
    pub instruction: &'a str,
}

/// 构造 MiMo 非流式合成请求体（原版 `MimoTTSRequest.toMap`：
/// `model`/`stream`/`messages`/`audio{format,voice?}`）。
/// `voice` 不在 [`MIMO_VOICES`] 内时回落默认音色（原版 `Voice.fromValue`）；
/// VoiceDesign 模式不带 voice 参数（见 [`MimoStyleOpts`]）。
pub fn mimo_request_body(text: &str, voice: &str, opts: &MimoStyleOpts) -> String {
    // 「有效」= 非空（去首尾空白）且 ≠「默认」——原版 isNotBlank + !"默认".equals。
    let valid = |s: &str| !s.trim().is_empty() && s != MIMO_STYLE_DEFAULT;
    let mut messages: Vec<Value> = Vec::new();
    let model;
    let audio;
    if opts.voicedesign {
        model = MIMO_MODEL_VOICE_DESIGN;
        // 原版 ofVoiceDesign：user(音色描述) + assistant(朗读文本)。
        if !opts.instruction.trim().is_empty() {
            messages.push(json!({ "role": "user", "content": opts.instruction }));
        }
        messages.push(json!({ "role": "assistant", "content": text }));
        audio = json!({ "format": "pcm16" });
    } else {
        model = MIMO_MODEL_PRESET;
        // 自然语言指令在前（原版 ofPresetWithInstruction 的 addUserMessage）。
        if valid(opts.instruction) {
            messages.push(json!({ "role": "user", "content": opts.instruction }));
        }
        // 音频标签：正文前缀 (风格)（原版 applyStyleTag/wrapCustomText）。
        let content = if valid(opts.style_tag) && !has_style_tag(text) {
            format!("({}){}", opts.style_tag, text)
        } else {
            text.to_owned()
        };
        messages.push(json!({ "role": "assistant", "content": content }));
        let voice = if MIMO_VOICES.contains(&voice) { voice } else { "mimo_default" };
        audio = json!({ "format": "pcm16", "voice": voice });
    }
    json!({
        "model": model,
        "stream": false,
        "messages": messages,
        "audio": audio,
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

    /// 无风格选项（预置音色、无标签、无指令）——2A 时期的默认形态。
    fn plain_opts() -> MimoStyleOpts<'static> {
        MimoStyleOpts { voicedesign: false, style_tag: "", instruction: "" }
    }

    #[test]
    fn request_body_matches_original_shape() {
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖", &plain_opts())).unwrap();
        assert_eq!(body["model"], "mimo-v2.5-tts");
        assert_eq!(body["stream"], false);
        assert_eq!(body["messages"][0]["role"], "assistant");
        assert_eq!(body["messages"][0]["content"], "朗读文本");
        assert_eq!(body["audio"]["format"], "pcm16");
        assert_eq!(body["audio"]["voice"], "冰糖");
        // 非法音色回落默认（原版 Voice.fromValue）。
        let body: Value = serde_json::from_str(&mimo_request_body("t", "不存在的音色", &plain_opts())).unwrap();
        assert_eq!(body["audio"]["voice"], "mimo_default");
    }

    #[test]
    fn styled_request_body_variants() {
        // 音频标签控制：正文前缀 (开心)。
        let opts = MimoStyleOpts { voicedesign: false, style_tag: "开心", instruction: "" };
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖", &opts)).unwrap();
        assert_eq!(body["model"], "mimo-v2.5-tts");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["content"], "(开心)朗读文本");
        // 「默认」标签不包裹。
        let opts = MimoStyleOpts { voicedesign: false, style_tag: MIMO_STYLE_DEFAULT, instruction: "" };
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖", &opts)).unwrap();
        assert_eq!(body["messages"][0]["content"], "朗读文本");
        // 正文已以标签字符开头：不重复包裹（原版 hasStyleTag 守卫）。
        let opts = MimoStyleOpts { voicedesign: false, style_tag: "开心", instruction: "" };
        let body: Value = serde_json::from_str(&mimo_request_body("（温柔）已带标签", "冰糖", &opts)).unwrap();
        assert_eq!(body["messages"][0]["content"], "（温柔）已带标签");
        // 自然语言指令：user 消息在前、正文不包裹。
        let opts = MimoStyleOpts { voicedesign: false, style_tag: "", instruction: "用温柔的语气朗读" };
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖", &opts)).unwrap();
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "用温柔的语气朗读");
        assert_eq!(body["messages"][1]["role"], "assistant");
        assert_eq!(body["messages"][1]["content"], "朗读文本");
        // 指令为「默认」/空白：不加 user 消息（原版 synthesizeAndPlayWithStyleControl 检查）。
        let opts = MimoStyleOpts { voicedesign: false, style_tag: "", instruction: "默认" };
        let body: Value = serde_json::from_str(&mimo_request_body("t", "冰糖", &opts)).unwrap();
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        // VoiceDesign：模型切换 + user(描述) + audio 不带 voice。
        let opts = MimoStyleOpts { voicedesign: true, style_tag: "开心", instruction: "年轻女性，声音温柔甜美" };
        let body: Value = serde_json::from_str(&mimo_request_body("朗读文本", "冰糖", &opts)).unwrap();
        assert_eq!(body["model"], "mimo-v2.5-tts-voicedesign");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "年轻女性，声音温柔甜美");
        assert_eq!(body["messages"][1]["role"], "assistant");
        assert_eq!(body["messages"][1]["content"], "朗读文本");
        assert_eq!(body["audio"]["format"], "pcm16");
        assert!(body["audio"].get("voice").is_none(), "voicedesign 不带 voice 参数");
    }

    #[test]
    fn has_style_tag_detects_leading_brackets() {
        assert!(has_style_tag("(开心)文本"));
        assert!(has_style_tag("（温柔）文本"));
        assert!(has_style_tag("[前缀]文本"));
        assert!(has_style_tag("【角色】文本"));
        assert!(!has_style_tag("普通文本"));
        assert!(!has_style_tag(""));
    }

    #[test]
    fn style_tag_table_is_consistent() {
        // 48 个标签、无重复、无空串（与原版 VoiceStyle 枚举一一对应）。
        assert_eq!(MIMO_STYLE_TAGS.len(), 48);
        assert!(MIMO_STYLE_TAGS.iter().all(|t| !t.is_empty()));
        let mut sorted = MIMO_STYLE_TAGS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 48, "标签不重复");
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