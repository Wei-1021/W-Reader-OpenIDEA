//! 移植自 `util.comm.StringTemplateEngine`：`${expression}` 占位符。
//!
//! 占位符内含 `+ - * / ( )` 时按一个小的从左到右栈式计算器求值（与原版
//! 一致）；否则按变量名查表。未知变量渲染为空，与原版 `render()` 一致。

use std::collections::HashMap;

/// 渲染 `template` 中的 `${...}` 占位符。
pub fn render(template: &str, vars: &HashMap<&str, Value>) -> String {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // 找到下一个 `${`
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            if let Some(end) = find_close(template, i + 2) {
                let expr = template[i + 2..end].trim();
                let value = eval_placeholder(expr, vars);
                out.push_str(&value);
                i = end + 1;
                continue;
            }
        }
        let ch_len = utf8_len(bytes[i]);
        out.push_str(&template[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// 从 `from` 起找闭合占位符的 `}` 下标。原版正则 `\$\{([^}]+)}` 不处理嵌套
/// 花括号，但规则从不嵌套；取第一个 `}` 与原版行为一致。
fn find_close(s: &str, from: usize) -> Option<usize> {
    s[from..].find('}').map(|i| from + i)
}

fn utf8_len(b: u8) -> usize {
    match b {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

/// 模板变量的取值。
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Str(s) => f.write_str(s),
            // 原版对整数值返回 `long`，否则返回 `double`。
            Value::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 9e15 {
                    write!(f, "{}", *n as i64)
                } else {
                    write!(f, "{n}")
                }
            }
        }
    }
}

fn eval_placeholder(expr: &str, vars: &HashMap<&str, Value>) -> String {
    if expr.is_empty() {
        return String::new();
    }
    if is_calculation(expr) {
        match evaluate(expr, vars) {
            Ok(v) => v.to_string(),
            // 算术里出现未定义变量：原版会抛异常，但一条规则不该拖垮整个
            // 命令 —— 渲染为空（如同无 Gson 的调用方所见），让调用方通过
            // 空 URL 发现问题。
            Err(_) => String::new(),
        }
    } else {
        vars.get(expr).map(|v| v.to_string()).unwrap_or_default()
    }
}

fn is_calculation(expr: &str) -> bool {
    expr.contains(['+', '-', '*', '/', '(', ')'])
}

/// 原版的栈式计算器：同样的从左到右分组，结果为整数时按整数输出。
fn evaluate(expr: &str, vars: &HashMap<&str, Value>) -> Result<Value, String> {
    let mut operands: Vec<f64> = Vec::new();
    let mut operators: Vec<char> = Vec::new();
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num: f64 = chars[start..i]
                .iter()
                .collect::<String>()
                .parse()
                .map_err(|_| format!("bad number in {expr}"))?;
            operands.push(num);
            i -= 1;
        } else if ch.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            match vars.get(name.as_str()) {
                Some(Value::Num(n)) => operands.push(*n),
                Some(Value::Str(s)) => {
                    let n: f64 = s.parse().map_err(|_| format!("variable {name} is not a number"))?;
                    operands.push(n);
                }
                None => return Err(format!("variable {name} is not defined")),
            }
            i -= 1;
        } else if ch == '(' {
            operators.push(ch);
        } else if ch == ')' {
            while operators.last().is_some_and(|&o| o != '(') {
                let b = operands.pop().ok_or("operand stack")?;
                let a = operands.pop().ok_or("operand stack")?;
                let op = operators.pop().ok_or("operator stack")?;
                operands.push(apply(op, a, b)?);
            }
            if operators.pop() != Some('(') {
                return Err("unbalanced parentheses".into());
            }
        } else if is_operator(ch) {
            while let Some(&top) = operators.last() {
                if top == '(' {
                    break;
                }
                let same_class = (is_add_sub(top) && is_add_sub(ch)) || (is_mul_div(top) && is_mul_div(ch));
                if !same_class {
                    break;
                }
                let b = operands.pop().ok_or("operand stack")?;
                let a = operands.pop().ok_or("operand stack")?;
                operators.pop();
                operands.push(apply(top, a, b)?);
            }
            operators.push(ch);
        }
        i += 1;
    }
    while let Some(op) = operators.pop() {
        let b = operands.pop().ok_or("operand stack")?;
        let a = operands.pop().ok_or("operand stack")?;
        operands.push(apply(op, a, b)?);
    }
    match operands.pop() {
        Some(v) => Ok(Value::Num(v)),
        None => Err("empty expression".into()),
    }
}

fn is_operator(c: char) -> bool {
    matches!(c, '+' | '-' | '*' | '/')
}
fn is_add_sub(c: char) -> bool {
    c == '+' || c == '-'
}
fn is_mul_div(c: char) -> bool {
    c == '*' || c == '/'
}

fn apply(op: char, a: f64, b: f64) -> Result<f64, String> {
    match op {
        '+' => Ok(a + b),
        '-' => Ok(a - b),
        '*' => Ok(a * b),
        '/' => {
            if b == 0.0 {
                Err("division by zero".into())
            } else {
                Ok(a / b)
            }
        }
        _ => Err(format!("unknown operator {op}")),
    }
}

/// 便捷函数：由字符串对构建变量表。
pub fn vars<'a>(pairs: &[(&'a str, &str)]) -> HashMap<&'a str, Value> {
    pairs.iter().map(|(k, v)| (*k, Value::Str((*v).to_owned()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v<'a>(pairs: &[(&'a str, &str)]) -> HashMap<&'a str, Value> {
        vars(pairs)
    }

    #[test]
    fn plain_variable_substitution() {
        let out = render("http://x/search?key=${key}&page=${page}", &v(&[("key", "斗罗"), ("page", "1")]));
        assert_eq!(out, "http://x/search?key=斗罗&page=1");
    }

    #[test]
    fn missing_variable_renders_empty() {
        assert_eq!(render("a${nope}b", &v(&[])), "ab");
    }

    #[test]
    fn arithmetic_expression() {
        let out = render("${(page-1)*10}", &v(&[("page", "3")]));
        assert_eq!(out, "20");
    }

    #[test]
    fn arithmetic_with_book_id() {
        let out = render("https://api/cdn/chapters/${bookId}/000", &v(&[("bookId", "abc")]));
        assert_eq!(out, "https://api/cdn/chapters/abc/000");
    }

    #[test]
    fn integer_results_drop_fraction() {
        // 4/2 结果是整数 → 原版按 long 输出。
        assert_eq!(render("${4/2}", &v(&[])), "2");
    }

    #[test]
    fn text_outside_placeholders_kept() {
        assert_eq!(render("plain ${a} text", &v(&[("a", "X")])), "plain X text");
    }

    #[test]
    fn chinese_keyword_survives() {
        let out = render("waps.php?searchkey=${key}", &v(&[("key", "完美世界")]));
        assert_eq!(out, "waps.php?searchkey=完美世界");
    }
}
