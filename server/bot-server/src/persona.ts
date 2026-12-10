type Request = <T>(method: string, payload?: unknown) => Promise<T>;
type Issue = { code: string; file: string | null; line: number | null; column?: number | null; message: string };
type Block = { id: string; title: string; file: string; text: string };
type Persona = {
  version: string; hash: string; source_label: string; dir: string | null; override_dir: string;
  loaded_at_ms: number; warnings: Issue[]; blocks: Block[]; last_error: Issue[] | null;
  assembled: { core: string; harness: string; scene: string };
};
type ReloadResult =
  | { ok: false; kept: { version: string; hash: string }; errors: Issue[] }
  | { ok: true; version: string; hash: string; changed: boolean; warnings: Issue[]; applied: { core_http: string } };

const PROMPTS = [["core", "小呆大脑"], ["harness", "OpenCode"], ["scene", "场景"]] as const;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text) node.textContent = text;
  return node;
}

export function issueLine(issue: Issue, prefix = ""): string {
  const where = issue.line == null ? "" : ` 第 ${issue.line} 行`;
  return `${prefix}${issue.file ?? "人设"}${where}：${issue.message}`;
}

export function reloadMessage(result: ReloadResult): string[] {
  if (!result.ok) {
    return [`人设没有重新加载，继续使用 ${result.kept.version}。`, ...result.errors.map((e) => issueLine(e))];
  }
  const head = result.changed
    ? `已重新加载人设 ${result.version}（${result.hash}）。下一轮对话开始生效。${result.applied.core_http === "pending" ? "正在进行的对话结束后应用到小呆大脑。" : ""}`
    : `文件没有变化，仍是 ${result.version}。`;
  return [head, ...result.warnings.map((w) => issueLine(w, "提醒："))];
}

export function mountPersona(panel: HTMLElement, request: Request, notice: (text: string, error?: boolean) => void) {
  let visible = false, generation = 0, selected = 0, prompt: (typeof PROMPTS)[number][0] = "core";
  let data: Persona | null = null;
  let resultLines: string[] = [], resultError = false;

  function render() {
    panel.replaceChildren();
    if (!data) return;
    const state = data;
    const summary = el("section", "cc-box");
    summary.append(el("h2", "", `当前生效：${state.version} · ${state.hash} · ${state.source_label}`));
    const loaded = new Date(state.loaded_at_ms).toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
    summary.append(el("p", "cc-muted", `来源：${state.dir ?? "内置"}　加载时间：${loaded}`));
    const actions = el("div", "cc-inline");
    const reload = el("button", "cc-button primary", "重新加载人设");
    const copy = el("button", "cc-button", "复制内置人设来编辑");
    const bundled = el("button", "cc-button quiet", "恢复内置默认");
    for (const button of [reload, copy, bundled]) { button.type = "button"; actions.append(button); }
    const act = (button: HTMLButtonElement, run: () => Promise<string[] | null>) => button.addEventListener("click", async () => {
      for (const b of [reload, copy, bundled]) b.disabled = true;
      try {
        const lines = await run();
        if (lines) resultLines = lines;
      } catch (error) {
        resultLines = [String(error)]; resultError = true; notice(String(error), true);
      }
      await refresh(true);
    });
    act(reload, async () => { const r = await request<ReloadResult>("persona.reload"); resultError = !r.ok; return reloadMessage(r); });
    act(copy, async () => {
      const r = await request<{ dir: string }>("persona.copy_bundled");
      resultError = false;
      return [`已复制到 ${r.dir}。编辑文件后点“重新加载人设”。`];
    });
    act(bundled, async () => {
      if (!window.confirm("把自定义人设移到一旁（不会删除），改用内置人设？")) return null;
      const r = await request<{ moved_to: string | null; reload: ReloadResult }>("persona.use_bundled");
      resultError = !r.reload.ok;
      return [...(r.moved_to ? [`原自定义人设已移到 ${r.moved_to}。`] : []), ...reloadMessage(r.reload)];
    });
    summary.append(actions);
    const result = el("div", resultError ? "cc-caption cc-error" : "cc-caption");
    result.setAttribute("aria-live", "polite");
    for (const line of resultLines) result.append(el("div", "", line));
    for (const w of resultLines.length ? [] : state.warnings) result.append(el("div", "", issueLine(w, "提醒：")));
    for (const e of resultLines.length ? [] : state.last_error ?? []) result.append(el("div", "", issueLine(e, "上次重新加载失败：")));
    summary.append(result);
    panel.append(summary);

    const blocks = el("section", "cc-box");
    blocks.append(el("h2", "", "人设内容"));
    const split = el("div", "cc-persona-split");
    const list = el("div", "cc-row-list");
    const block = state.blocks[Math.min(selected, state.blocks.length - 1)];
    state.blocks.forEach((item, index) => {
      const button = el("button", "cc-button quiet", item.title);
      button.type = "button";
      button.setAttribute("aria-pressed", String(item === block));
      button.addEventListener("click", () => { selected = index; render(); });
      list.append(button);
    });
    const body = el("div");
    if (block) {
      body.append(el("div", "cc-caption", `${block.file}（只读）`));
      body.append(el("pre", "cc-json cc-persona-text", block.text));
    }
    split.append(list, body);
    blocks.append(split);
    panel.append(blocks);

    const assembled = el("section", "cc-box");
    assembled.append(el("h2", "", "拼好的提示词"));
    const tabs = el("div", "cc-inline");
    for (const [id, label] of PROMPTS) {
      const button = el("button", "cc-button quiet", label);
      button.type = "button";
      button.setAttribute("aria-pressed", String(prompt === id));
      button.addEventListener("click", () => { prompt = id; render(); });
      tabs.append(button);
    }
    const copyText = el("button", "cc-button quiet", "复制");
    copyText.type = "button";
    copyText.addEventListener("click", () => {
      navigator.clipboard.writeText(state.assembled[prompt]).then(() => notice("已复制提示词"), (e) => notice(String(e), true));
    });
    tabs.append(copyText);
    assembled.append(tabs, el("pre", "cc-json cc-persona-text", state.assembled[prompt]));
    panel.append(assembled);
  }

  async function refresh(force = false) {
    if (!visible && !force) return;
    const current = ++generation;
    try {
      const next = await request<Persona>("persona.get");
      if (current !== generation) return;
      data = next;
      render();
    } catch (error) {
      if (current === generation) notice(String(error), true);
    }
  }

  return {
    show(next: boolean) {
      if (next === visible) return;
      visible = next;
      if (next) void refresh(); else generation++;
    },
  };
}
