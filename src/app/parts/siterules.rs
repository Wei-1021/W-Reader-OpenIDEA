//! 自定义书源分组（原版 CustomSiteUtil/SiteRuleService 对应物）：
//! 分组存储读写与迁移、生效分组切换、规则校验/保存/删除/导出。
use super::*;

impl Session {
    // ---------------- 自定义书源分组（原版 CustomSiteRuleDialogNew） ----------------

    /// 对应原版 `CustomSiteUtil.parseCustomSiteRule` + `JsonValidator.validateList`：
    /// trim → 必须 `[` 开头 `]` 结尾 → JSON 语法（行/列）→ 逐元素转 `SiteBean`。
    pub fn validate_site_rule(json_text: &str) -> Result<Vec<SiteBean>, String> {
        Self::prepare_group_content(json_text).map(|(sites, _, _)| sites)
    }

    /// 校验并规范化待保存内容，返回（书源列表, 写入分组的 JSON, 是否 Legado 转换）。
    /// 普通规则存**原文**（原版 originalStrMap 保留用户文本）；Legado 输入存
    /// 转换后的 SiteBean 数组（编辑器内容始终保持可再校验的 SiteBean 数组）。
    pub(super) fn prepare_group_content(raw: &str) -> Result<(Vec<SiteBean>, String, bool), String> {
        const NULL_ERR: &str = "自定义书源规则字符串为空";
        const FMT_ERR: &str = "自定义书源规则字符串格式错误";
        if raw.is_empty() {
            return Err(NULL_ERR.into());
        }
        let s = raw.trim();
        // Legado 自动识别（本版扩展，先于括号检查）：单对象或数组首元素含
        // bookSourceUrl / bookSourceName。
        let legado_hit = match serde_json::from_str::<Value>(s) {
            Ok(v @ Value::Object(_)) => {
                v.get("bookSourceUrl").is_some() || v.get("bookSourceName").is_some()
            }
            Ok(Value::Array(a)) => a.first().is_some_and(|f| {
                f.get("bookSourceUrl").is_some() || f.get("bookSourceName").is_some()
            }),
            _ => false,
        };
        if legado_hit {
            let conv = crate::engine::legado::convert(s)?;
            for w in conv.warnings.iter().take(8) {
                host::log(LogLevel::Warn, &format!("Legado 导入: {w}"));
            }
            if !conv.warnings.is_empty() {
                Self::notify_info(&format!(
                    "Legado 转换 {} 个书源，{} 条警告（详见日志）",
                    conv.sites.len(),
                    conv.warnings.len()
                ));
            }
            let content = serde_json::to_string_pretty(&conv.sites)
                .map_err(|e| format!("转换结果序列化失败: {e}"))?;
            return Ok((conv.sites, content, true));
        }
        if !s.starts_with('[') {
            return Err(format!("{FMT_ERR}:“[”符号缺失"));
        }
        if !s.ends_with(']') {
            return Err(format!("{FMT_ERR}:“]”符号缺失"));
        }
        let arr: Vec<Value> = serde_json::from_str(s)
            .map_err(|e| format!("规则校验失败：\nLine {}, Column {}: {}", e.line(), e.column(), e))?;
        let mut sites = Vec::with_capacity(arr.len());
        for v in arr {
            let site: SiteBean = serde_json::from_value(v)
                .map_err(|e| format!("规则校验失败：\nLine 0, Column 0: {e}"))?;
            sites.push(site);
        }
        Ok((sites, s.to_owned(), false))
    }

    /// 保存一个分组（原版 saveRule：校验 → 确认由调用方做 → 写组）。
    /// 保存的分组若正是当前生效分组，立即刷新生效书源。
    /// 返回（书源数, 是否 Legado 转换——转换时调用方需回显规范化内容）。
    pub fn save_group(&mut self, name: &str, content: &str) -> Result<(usize, bool), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("请输入分组名称".into());
        }
        if content.trim().is_empty() {
            return Err("请输入自定义书源规则".into());
        }
        let (sites, stored, converted) = Self::prepare_group_content(content)?;
        // 原版 saveRule：校验通过后弹「确定保存？」，确认才落盘。
        match host::confirm("提示", "确定保存？") {
            Ok(true) => {}
            Ok(false) => return Err("已取消".into()),
            Err(e) => return Err(format!("{e}")),
        }
        let n = sites.len();
        self.sites_store.groups.insert(name.to_owned(), stored);
        if self.sites_store.selected == name {
            self.refresh_sites();
        }
        self.save_sites();
        Ok((n, converted))
    }

    /// 导出当前生效分组的原始规则 JSON（返回 (分组名, JSON 文本)）。
    pub fn export_selected_group(&self) -> (String, String) {
        let key = if self.sites_store.groups.contains_key(&self.sites_store.selected) {
            self.sites_store.selected.clone()
        } else {
            DEFAULT_GROUP.to_owned()
        };
        let json = self.group_json(&key).unwrap_or("[]").to_owned();
        (key, json)
    }

    /// 删除分组（原版 deleteSelectedGroup：`Default` 不可删）。
    pub fn delete_group(&mut self, key: &str) -> Result<(), String> {
        if key.trim().is_empty() {
            return Err("请选择分组".into());
        }
        if key == DEFAULT_GROUP {
            return Err("默认分组不能删除".into());
        }
        if self.sites_store.groups.remove(key).is_none() {
            return Err("分组不存在".into());
        }
        if self.sites_store.selected == key {
            self.sites_store.selected = DEFAULT_GROUP.to_owned();
        }
        self.save_sites();
        self.refresh_sites();
        Ok(())
    }

}
