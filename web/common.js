// W-Reader 弹窗页面共享桥接：openidea.postMessage / onMessage JSON 协议。
// 页面加载即发 {op:"ready"}，插件回推该弹窗的完整 state 快照（{op:"state"}）。
(() => {
  const W = window;
  const listeners = [];

  function send(msg) { W.openidea.postMessage(JSON.stringify(msg)); }

  W.openidea.onMessage((raw) => {
    let msg;
    try { msg = JSON.parse(raw); } catch { return; }
    if (msg.op !== "state") return;
    for (const fn of listeners) fn(msg);
  });

  /** 订阅插件推送的 state。 */
  function onState(fn) { listeners.push(fn); }

  /** HTML 转义（属性与文本通用）。 */
  function esc(s) {
    return String(s ?? "")
      .replace(/&/g, "&amp;").replace(/</g, "&lt;")
      .replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  }

  /** 关闭当前弹窗（原版 OK/Cancel 均为关闭，无回滚）。 */
  function close() { W.openidea.dialog.close(); }

  /**
   * 绑定按钮：[data-close] 关闭弹窗；任意 [data-op] 发送 {op} 消息
   * （footer 的 OK/Cancel/刷新目录，以及内容区的 刷新 等）。
   */
  function bindFooter(root, afterSend) {
    root.querySelectorAll("[data-close]").forEach((b) =>
      b.addEventListener("click", close),
    );
    root.querySelectorAll("[data-op]").forEach((b) =>
      b.addEventListener("click", () => {
        send({ op: b.dataset.op });
        if (afterSend) afterSend(b.dataset.op);
      }),
    );
  }

  W.wreader = { send, onState, esc, close, bindFooter };

  // 就绪握手：等页面脚本注册完 onState（DOMContentLoaded 在 body 内
  // 同步脚本执行完之后触发）再通知插件，避免首帧 state 丢失。
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => send({ op: "ready" }), { once: true });
  } else {
    send({ op: "ready" });
  }
})();
