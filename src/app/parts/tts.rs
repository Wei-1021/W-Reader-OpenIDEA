//! 听书（TTS）会话：MiMo TTS 合成调度与阅读页播放协议。
//!
//! 移植原版 `TtsService` 的非流式分支（`mimoTTSWithPresetVoiceNonStream` +
//! `NonStreamTTSPlayer` 的切块语义）：朗读文本 = 章标题 +「。」+ 正文，
//! 清洗后按 200 字自然边界切块；页面请求一块、插件同步合成一块，
//! 推 `tts-audio`（base64 PCM16）给阅读页用 HTML5 Audio 顺序播放，
//! 播完一块页面发 `tts-next` 请求下一块——按需合成，内存占用小，
//! 用户中途停止即不再请求。
//!
//! 与原版的差异：无后台合成线程（WASM 单线程、宿主 fetch/websocket 为
//! 同步调用），改为页面驱动的逐块流水线；每块文本独立建立 Edge 连接
//! （原版一连接复用 5 段）。引擎由设置 `ttsEngine` 选择：
//! - `mimo`（默认）：HTTP POST 合成（见 `engine::tts`）；声音风格方式
//!   单选三态（音频标签/自然语言指令/VoiceDesign 音色设计，设置
//!   `mimoStyleMode`——设置页 `when` 链式联动使各字段互斥显示）；
//! - `edge`：WebSocket 合成 MP3（见 `engine::edge_tts`），免费无需密钥；
//!   风格/语速/音量经常量表校验后注入 SSML。
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

/// API Key 的密钥名（清单 `[[contributes.secrets]]` 声明）：用户在
/// 设置 › 插件 › W-Reader 的密码框填写，存 OS keychain。
const MIMO_KEY_SECRET: &str = "mimo-api-key";

/// 预设文案数据（原版 `SettingConstants.VOICE_STYLE_PRESETS` 15 条风格指令 /
/// `VOICE_DESC_PRESETS` 15 条音色描述，随包 assets JSON）。原版在设置表单以
/// 「预设」按钮弹对话框选择，本版实现为独立弹窗（`web/tts-presets.html`）。
const PRESETS_JSON: &str = include_str!("../../../assets/tts-presets.json");

/// 预设下拉的「自定义」值（设置页 `mimoStylePreset`/`mimoDescPreset`）：
/// 选中时不用预设，落到描述字段文本。
const MIMO_PRESET_CUSTOM: &str = "自定义";

/// Edge 合成收帧的空 drain 上限：真实宿主 `drain` 阻塞到消息到达或调用
/// 预算耗尽，连续空返回只出现在 mock（即时返回）——快速失败防死循环。
const EDGE_DRAIN_IDLE_LIMIT: u32 = 64;

impl Session {
    /// API Key 是否已配置（`secrets` 机制：密钥值存 OS keychain，插件代码
    /// 永不可读——只查「是否已存」，对齐原版 PasswordSafe 的安全级别）。
    pub fn tts_key_configured() -> bool {
        host::secret_is_set(MIMO_KEY_SECRET)
    }

    /// 朗读音色（设置页 `mimoVoice`，非法值回落默认）。
    pub fn tts_voice() -> String {
        host::setting_string("mimoVoice")
            .filter(|v| engine::MIMO_VOICES.contains(&v.as_str()))
            .unwrap_or_else(|| "mimo_default".into())
    }

    /// 听书引擎（设置页 `ttsEngine`）：`edge` / `mimo`，未知回落 `mimo`
    /// （原版默认 edge——本平台 edge 路径较新，已验证的 mimo 作默认）。
    pub fn tts_engine() -> String {
        host::setting_string("ttsEngine")
            .filter(|v| v == "edge" || v == "mimo")
            .unwrap_or_else(|| "mimo".into())
    }

    /// Edge 音色 shortName（设置页 `edgeVoice`，非法值回落默认「晓晓」）。
    pub fn edge_voice() -> String {
        host::setting_string("edgeVoice")
            .filter(|v| engine::EDGE_VOICES.iter().any(|(n, _, _)| n == v))
            .unwrap_or_else(|| engine::EDGE_VOICE_DEFAULT.to_owned())
    }

    /// Edge 风格 id（设置页 `edgeStyle`，非法值回落 `default`——原版
    /// `EdgeTTS.setStyleName` 未匹配回落 style_default 的语义）。
    pub fn edge_style() -> String {
        host::setting_string("edgeStyle")
            .filter(|v| engine::EDGE_STYLES.iter().any(|(id, _)| id == v))
            .unwrap_or_else(|| engine::EDGE_STYLE_DEFAULT.to_owned())
    }

    /// Edge 语速（设置页 `rate`，非法值回落 "1.0"——原版 `Settings.rate` 默认）。
    pub fn tts_rate() -> String {
        host::setting_string("rate")
            .filter(|v| engine::EDGE_RATE_VALUES.contains(&v.as_str()))
            .unwrap_or_else(|| engine::EDGE_RATE_DEFAULT.to_owned())
    }

    /// Edge 音量（设置页 `volume`，非法值回落 "100"——原版 `Settings.volume` 默认）。
    pub fn tts_volume() -> String {
        host::setting_string("volume")
            .filter(|v| engine::EDGE_VOLUME_VALUES.contains(&v.as_str()))
            .unwrap_or_else(|| engine::EDGE_VOLUME_DEFAULT.to_owned())
    }

    /// MiMo 声音风格方式（设置页 `mimoStyleMode`）：`tag`（音频标签）/
    /// `natural`（自然语言指令）/ `design`（VoiceDesign 音色设计）——
    /// 三选一，决定设置页显示哪个字段（`when` 链式联动互斥）与合成走
    /// 哪条路径；非法值回落音频标签。原版 `mimoModelType` +
    /// `mimoStyleControlType` 两字段（含自动推断）在此合并：自动推断
    /// 要求标签与描述字段同时显示，与互斥要求冲突，故移除。
    pub fn mimo_style_mode() -> String {
        host::setting_string("mimoStyleMode")
            .filter(|v| v == "tag" || v == "natural" || v == "design")
            .unwrap_or_else(|| "tag".into())
    }

    /// MiMo 音频风格标签（设置页 `mimoStyle`，非法值回落「默认」；仅 tag 方式使用）。
    pub fn mimo_style() -> String {
        host::setting_string("mimoStyle")
            .filter(|v| v == engine::MIMO_STYLE_DEFAULT || engine::MIMO_STYLE_TAGS.contains(&v.as_str()))
            .unwrap_or_else(|| engine::MIMO_STYLE_DEFAULT.to_owned())
    }

    /// MiMo 音色描述 / 自然语言风格指令——**三级解析**（natural/design 方式
    /// 使用，优先级从高到低）：
    /// 1. 预设弹窗覆盖（wreader:ttsdesc——设置页值不可程序化写入（SDK 设置
    ///    接口只读），弹窗「确定」写此覆盖位，显式覆盖最优先）；
    /// 2. 设置页预设下拉（原版「预设」弹窗的内嵌替代——设置页无按钮控件，
    ///    预设名以枚举下拉呈现，非「自定义」时查全文取代描述文本）；
    /// 3. 描述字段自由文本。
    pub fn mimo_description() -> String {
        let ovr = Self::tts_desc_override();
        if !ovr.is_empty() {
            return ovr;
        }
        if let Some(text) = Self::mimo_preset_text(&Self::mimo_style_mode()) {
            return text;
        }
        host::setting_string("mimoVoiceDescription")
            .map(|v| v.trim().to_owned())
            .unwrap_or_default()
    }

    /// 描述生效来源（预设弹窗徽标/状态快照）：`preset` 弹窗覆盖 /
    /// `dropdown` 设置页下拉预设 / `settings` 描述字段文本或空。
    pub(super) fn mimo_desc_source() -> &'static str {
        if !Self::tts_desc_override().is_empty() {
            "preset"
        } else if Self::mimo_preset_text(&Self::mimo_style_mode()).is_some() {
            "dropdown"
        } else {
            "settings"
        }
    }

    /// 预设下拉选择 → 预设全文：按当前声音风格方式取组查名（natural→风格
    /// 指令、design→音色描述；tag 方式不使用描述，恒 `None`）。「自定义」/
    /// 空/查无此名（如预设改名）返回 `None`，落到描述字段文本。
    fn mimo_preset_text(mode: &str) -> Option<String> {
        if mode == "tag" {
            return None;
        }
        let key = if mode == "design" { "mimoDescPreset" } else { "mimoStylePreset" };
        let name = host::setting_string(key)?.trim().to_owned();
        if name.is_empty() || name == MIMO_PRESET_CUSTOM {
            return None;
        }
        let (_, presets) = Self::tts_presets_for(mode);
        presets.iter().find(|p| p.name == name).map(|p| p.text.clone())
    }

    /// 按声音风格方式取预设组与组标签（原版设置表单按模型切换预设组：
    /// 预置音色→风格指令、voicedesign→音色描述；tag 方式不使用描述，仍给
    /// 风格指令组——切到自然语言前可先选好）。解析失败记日志并返回空组。
    pub(super) fn tts_presets_for(mode: &str) -> (String, Vec<TtsPreset>) {
        match serde_json::from_str::<TtsPresets>(PRESETS_JSON) {
            Ok(p) if mode == "design" => ("音色描述".to_owned(), p.desc),
            Ok(p) => ("风格指令".to_owned(), p.style),
            Err(e) => {
                host::log(LogLevel::Warn, &format!("parse tts presets: {e}"));
                (String::new(), Vec::new())
            }
        }
    }

    /// 朗读文本：章标题 +「。\n」+ 正文（原版 `ReaderOrchestrator.ttsChapterContent`）。
    /// 正文按 `para_starts` 归组：段内切块行直接拼接、段间换行；
    /// `⟦img⟧` 图片行（EPUB）跳过。
    pub fn tts_chapter_text(&self) -> String {
        let starts: std::collections::HashSet<u32> = self.state.para_starts.iter().copied().collect();
        let mut body = String::new();
        for (i, line) in self.state.lines.iter().enumerate() {
            if line.starts_with("⟦img⟧") {
                continue;
            }
            if i > 0 && starts.contains(&(i as u32)) {
                body.push('\n');
            }
            body.push_str(line);
        }
        let title = self.state.chapter_title.trim();
        let text = if title.is_empty() { body } else { format!("{title}。\n{body}") };
        engine::clean_text_for_tts(&text)
    }

    /// 开始/停止切换（原版 `AudioReadingAction` 的
    /// `toggleOrClearPreviousPlayback` 语义：活动中再点即停）。
    pub fn toggle_listen(&mut self) {
        if self.tts.active {
            self.stop_tts();
            return;
        }
        match self.start_tts() {
            Ok(()) => {
                // 多段时提示开始合成（原版 `onSynthesizeStart` 通知）。
                if self.tts.chunks.len() > 1 {
                    Self::notify_info(&format!(
                        "MiMo TTS 开始合成（共 {} 段），首段合成稍慢，请稍候...",
                        self.tts.chunks.len()
                    ));
                }
            }
            Err(e) => {
                // 音色设计缺描述时附「选择预设」按钮：通知动作是用户主动点击，
                // 命令上下文打开预设弹窗不受 webview 无人值守限制。
                if Self::tts_engine() == "mimo" && Self::mimo_style_mode() == "design" && Self::mimo_description().is_empty() {
                    let _ = host::notify_with_actions(
                        NotificationLevel::Warning,
                        "W-Reader",
                        &format!("听书失败：{e}"),
                        &[openidea_plugin::NotificationAction::new("选择预设", "tts-presets")],
                    );
                } else {
                    Self::notify_err(&format!("听书失败：{e}"));
                }
                self.set_status(format!("error:{e}"));
            }
        }
    }

    /// 开始听书：校验设置与内容 → 切块 → 就地合成首块。
    fn start_tts(&mut self) -> Result<(), String> {
        if self.state.lines.is_empty() {
            return Err("没有可朗读的内容".into());
        }
        // 仅 MiMo 引擎需要 API Key；Edge 免费无密钥。
        if Self::tts_engine() == "mimo" && !Self::tts_key_configured() {
            return Err("请先在 设置 › 插件 › W-Reader › 密钥 中配置 MiMo TTS API Key".into());
        }
        // 音色设计需要音色描述：原版 `MimoTTS.synthesize` 描述为空即
        // 不走 voicedesign 路径，本版直接提示填写、避免静默回落预置音色。
        if Self::tts_engine() == "mimo" && Self::mimo_style_mode() == "design" && Self::mimo_description().is_empty() {
            return Err("音色设计（VoiceDesign）需要先在 设置 › 插件 › W-Reader › 听书 中填写音色描述".into());
        }
        let text = self.tts_chapter_text();
        let chunks = engine::split_text_chunks(&text, engine::TTS_CHUNK_CHARS);
        if chunks.is_empty() {
            return Err("没有可朗读的内容".into());
        }
        self.tts = TtsSession {
            active: true,
            chunks,
            idx: 0,
            book_key: book_key_of(self.state.book.as_ref()),
            chapter_idx: self.state.chapter_idx,
        };
        // 首块合成失败则整个会话不开始（页面尚未播放任何内容）。
        if let Err(e) = self.synthesize_tts_chunk() {
            self.stop_tts();
            return Err(e);
        }
        Ok(())
    }

    /// 停止听书并清空会话（原版 `stopTTS`）。
    pub fn stop_tts(&mut self) {
        self.tts = TtsSession::default();
    }

    /// 页面播完一块请求下一块；已是末块则听书自然结束。
    pub fn advance_tts(&mut self) {
        if !self.tts.active {
            return;
        }
        self.tts.idx += 1;
        if self.tts.idx >= self.tts.chunks.len() {
            self.stop_tts();
            return;
        }
        if let Err(e) = self.synthesize_tts_chunk() {
            Self::notify_err(&format!("听书失败：{e}"));
            self.set_status(format!("error:{e}"));
            self.stop_tts();
        }
    }

    /// 合成当前 `tts.idx` 段并推给阅读页：按设置分派到 Edge / MiMo。
    /// 宿主 `fetch`/`websocket` 为同步调用（无原版后台合成线程），
    /// 单次预算经 `begin_task` 延长到 60 秒（对齐原版 `audioTimeout`
    /// 语义的连接/读超时）。
    fn synthesize_tts_chunk(&mut self) -> Result<(), String> {
        if Self::tts_engine() == "edge" {
            self.synthesize_edge_chunk()
        } else {
            self.synthesize_mimo_chunk()
        }
    }

    /// Edge TTS：WebSocket 合成一块（连接 → speech.config → SSML →
    /// 收帧至 `turn.end` → MP3 base64 推阅读页）。每块独立连接，
    /// 停止听书即不再发起下一块。
    fn synthesize_edge_chunk(&mut self) -> Result<(), String> {
        let chunk = self.tts.chunks.get(self.tts.idx).cloned().ok_or("听书段落已失效".to_owned())?;
        let project = host::invoking_project().ok_or("没有项目上下文，无法建立 Edge TTS 连接".to_owned())?;
        let url = format!("{}?X-ConnectionId={}", engine::EDGE_WS_URL, engine::edge_request_id());
        let req = host::WebSocketRequest {
            url,
            // 握手头（Sec-WebSocket-* 等）由宿主生成；微软端点校验 UA/Origin。
            headers: vec![
                ("User-Agent".to_owned(), engine::EDGE_UA.to_owned()),
                ("Origin".to_owned(), engine::EDGE_ORIGIN.to_owned()),
            ],
            subprotocol: String::new(),
        };
        let _task = host::begin_task("W-Reader: 听书合成（Edge）", true);
        let ws = host::WebSocket::connect(&project, &req)
            .map_err(|e| format!("Edge TTS 连接失败：{e}（需要 net:eastasia.api.speech.microsoft.com 能力）"))?;
        let (voice, locale) = engine::edge_voice(&Self::edge_voice());
        ws.send(engine::edge_config_message().as_bytes())
            .map_err(|e| format!("Edge TTS 发送配置失败：{e}"))?;
        // 风格/语速/音量：reader 已按常量表校验回落，直接注入 SSML。
        ws.send(
            engine::edge_ssml_message(
                voice,
                locale,
                &chunk,
                &Self::edge_style(),
                &Self::tts_rate(),
                &Self::tts_volume(),
            )
            .as_bytes(),
        )
        .map_err(|e| format!("Edge TTS 发送文本失败：{e}"))?;
        let audio = Self::drain_edge_audio(&ws)?;
        ws.close().map_err(|e| format!("Edge TTS 关闭连接失败：{e}"))?;
        host::log(LogLevel::Info, &format!("edge tts chunk {}: {} bytes mp3", self.tts.idx, audio.len()));
        self.push_tts_audio(&BASE64.encode(&audio));
        Ok(())
    }

    /// 收帧循环：文本控制帧（`turn.start` 忽略 / `turn.end` 完成）与
    /// 二进制音频帧（MP3 负载拼接）。独立成方法便于测试直接驱动。
    pub(super) fn drain_edge_audio(ws: &host::WebSocket) -> Result<Vec<u8>, String> {
        let mut audio: Vec<u8> = Vec::new();
        let mut idle: u32 = 0;
        loop {
            let batch = ws.drain(64).map_err(|e| format!("Edge TTS 连接错误：{e}"))?;
            let got = !batch.messages.is_empty();
            let mut done = false;
            for msg in &batch.messages {
                match engine::edge_parse_frame(msg) {
                    Some(engine::EdgeFrame::TurnEnd) => {
                        done = true;
                        break;
                    }
                    Some(engine::EdgeFrame::Audio(payload)) => audio.extend_from_slice(payload),
                    _ => {}
                }
            }
            if done {
                if audio.is_empty() {
                    return Err("Edge TTS 未返回音频数据".into());
                }
                return Ok(audio);
            }
            if batch.closed {
                return Err("Edge TTS 连接在合成完成前关闭".into());
            }
            if !got {
                idle += 1;
                if idle > EDGE_DRAIN_IDLE_LIMIT {
                    return Err("Edge TTS 合成超时（未收到服务端消息）".into());
                }
            }
        }
    }

    /// MiMo TTS：HTTP 合成一块。风格选项按 `mimoStyleMode` 装配：tag →
    /// 风格标签包裹；natural → 指令 user 消息；design → voicedesign 模型
    /// （描述即音色描述、不带 voice 参数）。
    fn synthesize_mimo_chunk(&mut self) -> Result<(), String> {
        let voice = Self::tts_voice();
        let chunk = self.tts.chunks.get(self.tts.idx).cloned().ok_or("听书段落已失效".to_owned())?;
        let (voicedesign, style_tag, instruction) = match Self::mimo_style_mode().as_str() {
            "design" => (true, String::new(), Self::mimo_description()),
            "natural" => (false, String::new(), Self::mimo_description()),
            _ => (false, Self::mimo_style(), String::new()),
        };
        let opts = engine::MimoStyleOpts { voicedesign, style_tag: &style_tag, instruction: &instruction };
        let body = engine::mimo_request_body(&chunk, &voice, &opts);
        let mut req = openidea_plugin::HttpRequest::post(engine::MIMO_TTS_URL, body)
            .header("Content-Type", "application/json")
            // 原版认证头为 `api-key`（MimoTTSClient.sendPostRequest），非 Bearer。
            // 密钥经 secrets 占位符由宿主发送时填入（需 `secrets` 能力），
            // 插件代码只见占位符、不见明文。
            .header("api-key", &format!("{{{{secret:{MIMO_KEY_SECRET}}}}}"));
        req.timeout_ms = Some(60_000);
        let _task = host::begin_task("W-Reader: 听书合成", true);
        let resp = host::fetch(&req).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("denied") || msg.contains("permission") {
                format!("{}, {}", msg, "网络权限被拒绝，请在 设置 › 插件 › W-Reader 中授予 api.xiaomimimo.com 后重试。".to_owned())
            } else {
                msg
            }
        })?;
        if resp.status >= 400 {
            return Err(format!("MiMo TTS HTTP {}", resp.status));
        }
        let parsed: Value = serde_json::from_slice(&resp.body).map_err(|_| "MiMo TTS 响应不是 JSON".to_owned())?;
        let data = engine::mimo_parse_audio(&parsed)?;
        // 记录 audio.data 特征（base64 长度/开头字符）便于排查真实格式：
        // 完整 WAV 以 UklGR（"RIFF"）开头、MP3 以 SUZk（"ID3"）或帧同步开头。
        host::log(
            LogLevel::Info,
            &format!(
                "mimo tts chunk {}: audio.data {} b64 chars, head={}",
                self.tts.idx,
                data.len(),
                data.chars().take(12).collect::<String>()
            ),
        );
        self.push_tts_audio(&data);
        Ok(())
    }

    /// 推一块已合成的音频（base64 PCM16）给当前活动的阅读视图。
    fn push_tts_audio(&self, data: &str) {
        let target = self.active_reader_view.as_deref().unwrap_or(VIEW);
        let msg = json!({
            "op": "tts-audio",
            "idx": self.tts.idx,
            "total": self.tts.chunks.len(),
            "data": data,
        });
        let raw = msg.to_string().replace('<', "\\u003c");
        if let Err(e) = host::post_view_message(target, &raw) {
            host::log(LogLevel::Debug, &format!("push tts audio: {e}"));
        }
    }
}
