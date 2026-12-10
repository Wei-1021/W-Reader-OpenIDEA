//! Edge TTS（微软在线语音）：WebSocket 协议的纯函数部分——消息构造
//! （speech.config / SSML）、中文音色表与帧解析辅助。移植原版
//! `tts/edge`（EdgeTTS / SSMLPayload / VoiceFormat / VoiceRole 中文部分）。
//!
//! 协议（对齐原版 EdgeTTS.java）：连接 `wss://eastasia.api.speech.microsoft.com/...`
//! （带 UA/Origin 头，握手头由宿主生成）→ 发 speech.config（输出 MP3）→
//! 发 SSML 文本消息 → 服务端回文本控制帧（`turn.start`/`turn.end`）与
//! 二进制音频帧（`头部\r\n\r\n` + MP3 负载）；收到 `turn.end` 即该段合成完毕。
//!
//! 与原版的差异：播放端为阅读页 webview（MP3 浏览器原生可播），非 JLayer
//! 本地声卡；每块文本独立连接（原版一连接复用 5 段）；时间戳用干净的 UTC
//! `...Z`（原版为本地偏移格式后再拼 `Z`）；SSML 内容做 XML 转义（原版未
//! 转义，含 `<`/`&` 的文本会破坏报文）。风格/语速/音量已移植（阶段 2B）：
//! app 层按 [`EDGE_STYLES`]/[`EDGE_RATE_VALUES`]/[`EDGE_VOLUME_VALUES`]
//! 常量表校验设置值后注入 [`edge_ssml_message`]（原版 `EdgeTTS.setRate/
//! setVolume/setStyleName` 链）。

/// WebSocket 端点（原版 `EdgeTTS.WS_URL`）。
pub const EDGE_WS_URL: &str = "wss://eastasia.api.speech.microsoft.com/cognitiveservices/websocket/v1";
/// 握手 Origin 头（原版 `WS_ORIGIN`；微软端点校验）。
pub const EDGE_ORIGIN: &str = "https://speech.microsoft.com";
/// 握手 User-Agent 头（原版 `WS_UA`；微软端点校验）。
pub const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/111.0.0.0 Safari/537.36 Edg/111.0.1661.44";
/// 音频输出格式（原版推荐值：24kHz 48kbit 单声道 MP3）。
pub const EDGE_AUDIO_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";

/// 音频控制帧标记（原版 `TURN_START`/`TURN_END`）。
pub const EDGE_TURN_START: &str = "turn.start";
pub const EDGE_TURN_END: &str = "turn.end";

/// 中文音色表：`(shortName, locale, 昵称)`——原版 `VoiceRole` 枚举的中文
/// 部分（含方言/粤/湾共 23 项）。设置页 enum 存 shortName、`enumOptions`
/// 显示昵称；全量音色 300+ 超出设置 enum 上限（100），故只收录中文。
pub const EDGE_VOICES: [(&str, &str, &str); 23] = [
    ("zh-CN-XiaoxiaoNeural", "zh-CN", "晓晓"),
    ("zh-CN-XiaoshuangNeural", "zh-CN", "晓双"),
    ("zh-CN-XiaoyouNeural", "zh-CN", "晓悠"),
    ("zh-CN-XiaochenNeural", "zh-CN", "晓辰"),
    ("zh-CN-XiaohanNeural", "zh-CN", "晓涵"),
    ("zh-CN-XiaomengNeural", "zh-CN", "晓梦"),
    ("zh-CN-XiaoxuanNeural", "zh-CN", "晓萱"),
    ("zh-CN-XiaorouNeural", "zh-CN", "晓柔"),
    ("zh-CN-XiaoqiuNeural", "zh-CN", "晓秋"),
    ("zh-CN-XiaoyiNeural", "zh-CN", "晓伊"),
    ("zh-CN-liaoning-XiaobeiNeural", "zh-CN-liaoning", "晓北"),
    ("zh-CN-shaanxi-XiaoniNeural", "zh-CN-shaanxi", "晓妮"),
    ("zh-HK-HiuGaaiNeural", "zh-HK", "曉佳"),
    ("zh-HK-HiuMaanNeural", "zh-HK", "曉曼"),
    ("zh-TW-HsiaoChenNeural", "zh-TW", "曉臻"),
    ("zh-TW-HsiaoYuNeural", "zh-TW", "曉雨"),
    ("zh-CN-YunjianNeural", "zh-CN", "云健"),
    ("zh-CN-YunxiNeural", "zh-CN", "云希"),
    ("zh-CN-YunxiaNeural", "zh-CN", "云夏"),
    ("zh-CN-YunyangNeural", "zh-CN", "云扬"),
    ("zh-CN-guangxi-YunqiNeural", "zh-CN-guangxi", "云奇"),
    ("zh-HK-WanLungNeural", "zh-HK", "雲龍"),
    ("zh-TW-YunJheNeural", "zh-TW", "雲哲"),
];

/// 默认音色：晓晓（原版 `Settings.voiceRole` 默认「晓晓」）。
pub const EDGE_VOICE_DEFAULT: &str = "zh-CN-XiaoxiaoNeural";

/// 按 shortName 查音色，返回 `(shortName, locale)`；未知回落默认音色
/// （原版 `VoiceRole.getByShortName` 失败回落默认的语义）。
pub fn edge_voice(name: &str) -> (&'static str, &'static str) {
    EDGE_VOICES
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(n, l, _)| (*n, *l))
        .unwrap_or((EDGE_VOICE_DEFAULT, "zh-CN"))
}

/// Edge 风格表：`(风格 id, 中文标签)`——原版 `VoiceStyle` 枚举 38 项。
/// 设置页 enum 存风格 id、`enumOptions` 显示中文标签；app 层按此表校验
/// 取值（非法回落 [`EDGE_STYLE_DEFAULT`]，原版 `EdgeTTS.setStyleName`
/// 未匹配回落 style_default 的语义）。注意：并非所有音色都支持全部风格
/// （原版 UI 以 `EdgeTTS-Role-Style.json` 按音色过滤可选风格，本版静态
/// 表——服务端不支持某音色×风格组合时行为取决于服务端）。
pub const EDGE_STYLES: [(&str, &str); 38] = [
    ("default", "默认"),
    ("advertisement_upbeat", "广告"),
    ("affectionate", "深情"),
    ("angry", "愤怒"),
    ("assistant", "助理"),
    ("calm", "平静"),
    ("chat", "聊天"),
    ("chat-casual", "聊天 - 休闲"),
    ("cheerful", "愉快"),
    ("customerservice", "客户服务"),
    ("depressed", "压抑"),
    ("disgruntled", "不悦"),
    ("documentary-narration", "纪录片"),
    ("embarrassed", "尴尬"),
    ("empathetic", "同情"),
    ("envious", "羡慕"),
    ("excited", "兴奋"),
    ("fearful", "恐惧"),
    ("friendly", "友好"),
    ("gentle", "温和"),
    ("hopeful", "希望"),
    ("lyrical", "抒情"),
    ("narration-professional", "专业"),
    ("narration-relaxed", "旁白 - 放松"),
    ("newscast", "新闻"),
    ("newscast-casual", "新闻 - 休闲"),
    ("newscast-formal", "新闻 - 正式"),
    ("poetry-reading", "诗歌朗诵"),
    ("sad", "悲伤"),
    ("serious", "严肃"),
    ("shouting", "喊话"),
    ("sports_commentary", "体育解说"),
    ("sports_commentary_excited", "体育解说 - 兴奋"),
    ("whispering", "语调小"),
    ("terrified", "害怕"),
    ("unfriendly", "冷淡"),
    ("sorry", "抱歉"),
    ("livecommercial", "实时广告"),
];
/// 默认风格 id（原版 `SSMLPayload.style` 默认值）。
pub const EDGE_STYLE_DEFAULT: &str = "default";

/// Edge 语速选项（原版 `SettingConstants.RATE_OPTIONS`）：相对倍率，
/// 原样写入 SSML `prosody rate='…'`（原版 `EdgeTTS.setRate(rate.toString())`）。
pub const EDGE_RATE_VALUES: [&str; 8] =
    ["0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0"];
/// 默认语速（原版 `Settings.rate` 默认 1.0，`Float.toString()` 为 "1.0"）。
pub const EDGE_RATE_DEFAULT: &str = "1.0";

/// Edge 音量选项（原版 `SettingConstants.VOLUME_OPTIONS`）：绝对值 0–100，
/// 原样写入 SSML `prosody volume='…'`（原版 `EdgeTTS.setVolume(volume.toString())`）。
pub const EDGE_VOLUME_VALUES: [&str; 11] =
    ["0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100"];
/// 默认音量（原版 `Settings.volume` 默认 100，`Integer.toString()` 为 "100"）。
pub const EDGE_VOLUME_DEFAULT: &str = "100";

const ELLIPSIS_BREAK: &str = "<break time=\"600ms\"/>";

/// 累积的句点数落盘：≥3 个换成停顿标签，否则原样保留。
fn flush_dots(dots: usize, out: &mut String) {
    if dots >= 3 {
        out.push_str(ELLIPSIS_BREAK);
    } else {
        for _ in 0..dots {
            out.push('.');
        }
    }
}

/// 省略号 → SSML 停顿标签（原版 `EdgeTTS.replaceEllipsis` 的正则
/// `[…]{1,}|\.{3,}`：连续的 `…` 或连续三个以上句号各换成一个 600ms 停顿）。
fn replace_ellipsis(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut dots = 0;
    let mut in_ellipsis = false;
    for ch in text.chars() {
        if ch == '.' {
            dots += 1;
            in_ellipsis = false;
            continue;
        }
        flush_dots(dots, &mut out);
        dots = 0;
        if ch == '…' {
            // 连续的 … 合并为一个停顿（原版正则 {1,} 语义）。
            if !in_ellipsis {
                out.push_str(ELLIPSIS_BREAK);
            }
            in_ellipsis = true;
        } else {
            out.push(ch);
            in_ellipsis = false;
        }
    }
    flush_dots(dots, &mut out);
    out
}

/// XML 文本转义（原版未做；含 `<`/`&` 的小说文本会破坏 SSML 报文）。
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// 当前 UTC 时间的 ISO 格式时间戳（`YYYY-MM-DDTHH:MM:SSZ`）。
/// WASM 无本地时区库，用干净的 UTC（原版为本地偏移格式后再拼 `Z`）。
pub fn edge_timestamp_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // civil_from_days（Howard Hinnant 算法）：1970 起的天数 → 公历日期。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe as i64 + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", tod / 3600, tod / 60 % 60, tod % 60)
}

/// 32 位 hex 请求号（原版 `UUID.randomUUID` 去连字符；WASM 无 rand，
/// 用纳秒时间 + 原子计数器混合，单插件内唯一即可）。
pub fn edge_request_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!("{:016x}{:016x}", nanos ^ 0x9E37_79B9_7F4A_7C15, (n as u64).rotate_left(32) ^ nanos)
}

/// speech.config 消息（原版 `VoiceFormat.asJson(audio_24khz_48kbitrate_mono_mp3)`）：
/// 声明输出格式，服务端才开始回音频帧。
pub fn edge_config_message() -> String {
    format!(
        "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"true\"}},\"outputFormat\":\"{fmt}\"}}}}}}}}",
        ts = edge_timestamp_utc(),
        fmt = EDGE_AUDIO_FORMAT,
    )
}

/// SSML 文本消息（原版 `SSMLPayload.toString` 模板 + `EdgeTTS` 运行时参数）：
/// 风格/语速/音量由 app 层经 [`EDGE_STYLES`]/[`EDGE_RATE_VALUES`]/
/// [`EDGE_VOLUME_VALUES`] 校验后注入——三者均为受控值（不含引号/尖括号），
/// 无注入风险；非法值已在 app 层回落默认。
/// 先 XML 转义原文、再做省略号替换——反转义顺序会把插入的 `<break/>`
/// 标签一起转义掉（`…` 与 `.` 不受转义影响，替换语义不变）。
pub fn edge_ssml_message(voice: &str, locale: &str, content: &str, style: &str, rate: &str, volume: &str) -> String {
    let body = replace_ellipsis(&escape_xml(content));
    format!(
        "X-RequestId:{rid}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}\r\nPath:ssml\r\n\r\n<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xmlns:mstts='https://www.w3.org/2001/mstts' xmlns:emo='http://www.w3.org/2009/10/emotionml' xml:lang='{locale}'>\r\n<voice name='{voice}'><mstts:express-as style='{style}'><prosody pitch='+0Hz' rate='{rate}' volume='{volume}'>{body}</prosody></mstts:express-as></voice></speak>",
        rid = edge_request_id(),
        ts = edge_timestamp_utc(),
    )
}

/// 解析一条 WebSocket 消息：
/// - 文本控制帧（`{` 开头的 JSON）→ `Some(EdgeFrame::TurnStart/TurnEnd)`；
/// - 二进制音频帧 → `Some(EdgeFrame::Audio(payload))`（`头部\r\n\r\n` 后的
///   MP3 负载；无头部时整条视为音频）；
/// - 其它文本帧（会话/边界事件）→ `None`。
///
/// 原版靠 java-websocket 的 String/ByteBuffer 回调区分文本与二进制；
/// SDK 的 `websocket-batch` 只给字节，按首字节与分隔符区分。
#[derive(Debug)]
pub enum EdgeFrame<'a> {
    TurnStart,
    TurnEnd,
    Audio(&'a [u8]),
}

pub fn edge_parse_frame(msg: &[u8]) -> Option<EdgeFrame<'_>> {
    if msg.first() == Some(&b'{') {
        let text = String::from_utf8_lossy(msg);
        if text.contains(EDGE_TURN_END) {
            return Some(EdgeFrame::TurnEnd);
        }
        if text.contains(EDGE_TURN_START) {
            return Some(EdgeFrame::TurnStart);
        }
        return None;
    }
    Some(EdgeFrame::Audio(match msg.windows(4).position(|w| w == b"\r\n\r\n") {
        Some(pos) => &msg[pos + 4..],
        None => msg,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_table_is_consistent() {
        assert_eq!(EDGE_VOICES.len(), 23);
        assert!(EDGE_VOICES.iter().all(|(n, _, nick)| !n.is_empty() && !nick.is_empty()));
        // 查询：已知/未知/默认回落。
        assert_eq!(edge_voice("zh-CN-XiaoxiaoNeural"), ("zh-CN-XiaoxiaoNeural", "zh-CN"));
        assert_eq!(edge_voice("zh-CN-liaoning-XiaobeiNeural").1, "zh-CN-liaoning");
        assert_eq!(edge_voice("不存在的音色"), (EDGE_VOICE_DEFAULT, "zh-CN"));
    }

    #[test]
    fn timestamp_and_request_id() {
        let ts = edge_timestamp_utc();
        assert_eq!(ts.len(), 20, "{ts}");
        assert!(ts.ends_with('Z') && &ts[4..5] == "-" && ts.chars().nth(10) == Some('T'), "{ts}");
        let y: i32 = ts[..4].parse().unwrap();
        assert!(y >= 2024, "{ts}");
        // 请求号：32 位 hex、连续调用不重复。
        let a = edge_request_id();
        let b = edge_request_id();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn config_message_matches_original_shape() {
        let msg = edge_config_message();
        assert!(msg.starts_with("X-Timestamp:"));
        assert!(msg.contains("Content-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n"));
        assert!(msg.contains(r#""outputFormat":"audio-24khz-48kbitrate-mono-mp3""#));
        assert!(msg.contains(r#""sentenceBoundaryEnabled":"false""#));
    }

    #[test]
    fn ssml_message_matches_original_shape() {
        // 默认参数 = 原版运行时默认（configureEdgeTTS 以 Float/Integer.toString
        // 写入：rate "1.0"、volume "100"）。
        let msg = edge_ssml_message("zh-CN-YunxiNeural", "zh-CN", "云希朗读。", EDGE_STYLE_DEFAULT, EDGE_RATE_DEFAULT, EDGE_VOLUME_DEFAULT);
        assert!(msg.contains("Content-Type:application/ssml+xml\r\n"));
        assert!(msg.contains("Path:ssml\r\n\r\n"));
        assert!(msg.contains("xml:lang='zh-CN'"), "{msg}");
        assert!(msg.contains("<voice name='zh-CN-YunxiNeural'>"), "{msg}");
        assert!(msg.contains("style='default'"), "{msg}");
        assert!(msg.contains("rate='1.0' volume='100'"), "{msg}");
        assert!(msg.contains(">云希朗读。</prosody>"), "{msg}");
        // X-RequestId 为 32 位 hex。
        let rid = msg.lines().next().unwrap().strip_prefix("X-RequestId:").unwrap();
        assert_eq!(rid.len(), 32);
    }

    #[test]
    fn ssml_message_injects_style_rate_volume() {
        // 阶段 2B：风格/语速/音量注入 SSML（express-as style + prosody）。
        let msg = edge_ssml_message("zh-CN-XiaoxiaoNeural", "zh-CN", "愉快朗读。", "cheerful", "1.5", "80");
        assert!(msg.contains("style='cheerful'"), "{msg}");
        assert!(msg.contains("rate='1.5' volume='80'"), "{msg}");
    }

    #[test]
    fn style_rate_volume_tables_are_consistent() {
        // 风格表：38 项、id 唯一、默认在列。
        assert_eq!(EDGE_STYLES.len(), 38);
        let mut ids: Vec<&str> = EDGE_STYLES.iter().map(|(id, _)| *id).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "风格 id 不重复");
        assert!(EDGE_STYLES.iter().any(|(id, _)| *id == EDGE_STYLE_DEFAULT));
        // 语速/音量表：默认在列、数值可解析。
        assert!(EDGE_RATE_VALUES.contains(&EDGE_RATE_DEFAULT));
        assert!(EDGE_RATE_VALUES.iter().all(|v| v.parse::<f32>().is_ok()));
        assert!(EDGE_VOLUME_VALUES.contains(&EDGE_VOLUME_DEFAULT));
        assert!(EDGE_VOLUME_VALUES.iter().all(|v| v.parse::<i32>().is_ok()));
    }

    #[test]
    fn ellipsis_becomes_break_and_xml_is_escaped() {
        let msg = edge_ssml_message("zh-CN-XiaoxiaoNeural", "zh-CN", "等等……真的吗？...好 <&>", EDGE_STYLE_DEFAULT, EDGE_RATE_DEFAULT, EDGE_VOLUME_DEFAULT);
        // … 与 ... 各换成一个停顿标签。
        assert_eq!(msg.matches("<break time=\"600ms\"/>").count(), 2, "{msg}");
        assert!(msg.contains("&lt;&amp;&gt;"), "{msg}");
        // 普通句号保留。
        assert!(msg.contains("真的吗？"), "{msg}");
    }

    #[test]
    fn frame_parsing_splits_text_and_binary() {
        // 文本控制帧。
        assert!(matches!(edge_parse_frame(b"{\"path\":\"turn.start\"}"), Some(EdgeFrame::TurnStart)));
        assert!(matches!(edge_parse_frame(b"{\"path\":\"turn.end\"}"), Some(EdgeFrame::TurnEnd)));
        // 其它文本帧被忽略。
        assert!(edge_parse_frame(b"{\"path\":\"session\"}").is_none());
        // 二进制音频帧：头部 + \r\n\r\n + MP3 负载（取第一个空行分隔）。
        let frame = b"X-RequestId:abc\r\nPath:audio\r\nX-Content-Type:audio/mpeg\r\n\r\n\xFF\xFB\x94\x00";
        match edge_parse_frame(frame) {
            Some(EdgeFrame::Audio(payload)) => assert_eq!(payload, b"\xFF\xFB\x94\x00"),
            other => panic!("expected audio, got {other:?}"),
        }
        // 无头部的裸音频帧：整条即负载。
        match edge_parse_frame(b"\xFF\xFB raw") {
            Some(EdgeFrame::Audio(payload)) => assert_eq!(payload, b"\xFF\xFB raw"),
            other => panic!("expected audio, got {other:?}"),
        }
    }
}