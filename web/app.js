(() => {
  "use strict";

  const mode = document.body.dataset.mode || "auto";
  const root = document.getElementById("app");
  const ICONS = {
    refresh:
      '<path d="M13.2 5.1A5.8 5.8 0 1 0 14 9"/><path d="M13.4 2.6v3.1h-3.1"/>',
    plus: '<path d="M8 3.2v9.6M3.2 8h9.6"/>',
    folderPlus:
      '<path d="M1.8 4.2h4l1.3 1.5h6.9v7.1a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1V4.2Z"/><path d="M8.8 9.1h3.1M10.35 7.55v3.1"/>',
    expand:
      '<path d="M5.2 3.1 10 8l-4.8 4.9M10.4 3.1 15.2 8l-4.8 4.9"/>',
    collapse:
      '<path d="M10.8 3.1 6 8l4.8 4.9M5.6 3.1 0.8 8l4.8 4.9"/>',
    search: '<circle cx="7" cy="7" r="4.2"/><path d="m10.1 10.1 3.4 3.4"/>',
    upload:
      '<path d="M8 11.6V2.9M5.1 5.7 8 2.8l2.9 2.9"/><path d="M2.4 9.2v3.1a1 1 0 0 0 1 1h9.2a1 1 0 0 0 1-1V9.2"/>',
    download:
      '<path d="M8 2.7v8.7M5.1 8.7 8 11.6l2.9-2.9"/><path d="M2.4 9.3v3a1 1 0 0 0 1 1h9.2a1 1 0 0 0 1-1v-3"/>',
    cloud:
      '<path d="M4.5 12.5h7.3a2.3 2.3 0 0 0 .2-4.6 3.6 3.6 0 0 0-6.9-.8 2.7 2.7 0 0 0-.6 5.4Z"/><path d="M8 10.8V6.9M6.5 8.3 8 6.8l1.5 1.5"/>',
    cloudDown:
      '<path d="M4.5 12.5h7.3a2.3 2.3 0 0 0 .2-4.6 3.6 3.6 0 0 0-6.9-.8 2.7 2.7 0 0 0-.6 5.4Z"/><path d="M8 6.9v3.9M6.5 9.4 8 10.9l1.5-1.5"/>',
    share:
      '<circle cx="12.3" cy="3.7" r="1.8"/><circle cx="3.7" cy="8" r="1.8"/><circle cx="12.3" cy="12.3" r="1.8"/><path d="m5.3 7.1 5.2-2.5M5.3 8.9l5.2 2.5"/>',
    gear:
      '<circle cx="8" cy="8" r="2.2"/><path d="M8 1.9v1.5M8 12.6v1.5M14.1 8h-1.5M3.4 8H1.9M12.3 3.7l-1.1 1.1M4.8 11.2l-1.1 1.1M12.3 12.3l-1.1-1.1M4.8 4.8 3.7 3.7"/>',
    history:
      '<path d="M2.5 8a5.5 5.5 0 1 0 1.6-3.9"/><path d="M2.4 2.7v3.1h3.1M8 4.7V8l2.1 1.3"/>',
    play: '<path d="M4.2 2.8 12.6 8l-8.4 5.2V2.8Z"/>',
    save:
      '<path d="M2.7 2.8h8.1l2.5 2.5v7.9a.9.9 0 0 1-.9.9H3.6a.9.9 0 0 1-.9-.9V2.8Z"/><path d="M5 2.8v3.4h5V2.8M5 13.1V9.5h6v3.6"/>',
    record: '<path d="M4 2.2h8v11.6L8 10.9l-4 2.9V2.2Z"/>',
    copy:
      '<rect x="5.1" y="5.1" width="8.1" height="8.1" rx=".8"/><path d="M10.9 5.1V2.8a.8.8 0 0 0-.8-.8H2.8a.8.8 0 0 0-.8.8v7.3c0 .4.4.8.8.8h2.3"/>',
    trash:
      '<path d="M3.1 4.2h9.8M6.1 4.2V2.6h3.8v1.6M4.3 4.2l.6 9.1h6.2l.6-9.1"/><path d="M6.5 6.5v4.4M9.5 6.5v4.4"/>',
    chevronRight: '<path d="m6 3.5 4.2 4.5L6 12.5"/>',
    chevronDown: '<path d="m3.5 6 4.5 4.2L12.5 6"/>',
    code: '<path d="m5.5 4-4 4 4 4M10.5 4l4 4-4 4M9.2 2.7 6.8 13.3"/>',
    link:
      '<path d="M6.5 9.5 9.5 6.5M5.4 11.8l-1 .9a2.6 2.6 0 0 1-3.6-3.6l2-2a2.6 2.6 0 0 1 3.7 0M10.6 4.2l1-.9a2.6 2.6 0 0 1 3.6 3.6l-2 2a2.6 2.6 0 0 1-3.7 0"/>',
    more:
      '<circle cx="3.2" cy="8" r="1"/><circle cx="8" cy="8" r="1"/><circle cx="12.8" cy="8" r="1"/>',
    close: '<path d="m3.5 3.5 9 9M12.5 3.5l-9 9"/>',
    eye:
      '<path d="M1.5 8s2.4-4.3 6.5-4.3S14.5 8 14.5 8s-2.4 4.3-6.5 4.3S1.5 8 1.5 8Z"/><circle cx="8" cy="8" r="1.8"/>',
    folder:
      '<path d="M1.8 4.2h4l1.3 1.5h6.9v7.1a1 1 0 0 1-1 1H2.8a1 1 0 0 1-1-1V4.2Z"/>',
    module:
      '<path d="m8 1.8 5.6 3.1v6.2L8 14.2l-5.6-3.1V4.9L8 1.8Z"/><path d="m2.6 5 5.4 3 5.4-3M8 8v6"/>',
    package:
      '<path d="M2 4.3h12v8.2H2zM2 7h12M5 4.3v2.3M11 4.3v2.3"/>',
    class:
      '<path d="M2.2 4.2h11.6v8.1H2.2z"/><path d="M4.2 2.3h7.6v1.9M4.7 7.1h2.2M4.7 9.4h4.9"/>',
  };

  const api = {
    mode,
    tree: [],
    total: 0,
    selected: null,
    selectedKind: "none",
    apiKey: null,
    detail: null,
    model: null,
    draft: null,
    response: null,
    historyCount: 0,
    env: "默认环境",
    envs: [],
    project: "",
    hint: "",
    error: null,
  };
  let query = "";
  let collapsed = new Set();
  let collapsedReady = false;
  let activeTab = "query";
  let responseTab = "pretty";
  let draftTimer = 0;
  let toastTimer = 0;
  let contextMenu = null;
  let historyEntries = [];
  let historyKey = "";
  let splitterStart = null;

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  function icon(name, className = "") {
    const body = ICONS[name] || ICONS.more;
    return `<svg class="${className}" viewBox="0 0 16 16" aria-hidden="true">${body}</svg>`;
  }

  function post(payload) {
    try {
      if (window.openidea && typeof window.openidea.postMessage === "function") {
        window.openidea.postMessage(JSON.stringify(payload));
      }
    } catch (error) {
      showToast(`页面消息发送失败：${error.message || error}`, "error");
    }
  }

  function showToast(message, kind = "info") {
    const host = document.getElementById("toast");
    if (!host) return;
    window.clearTimeout(toastTimer);
    host.className = `toast visible ${kind}`;
    host.innerHTML = `${icon(kind === "error" ? "close" : "play")}<span>${escapeHtml(message)}</span>`;
    toastTimer = window.setTimeout(() => {
      host.className = "toast";
    }, kind === "error" ? 6000 : 3200);
  }

  function methodClass(method) {
    return `method-${String(method || "GET").toUpperCase()}`;
  }

  function methodBadge(method) {
    return `<span class="method-badge ${methodClass(method)}">${escapeHtml(
      String(method || "GET").toUpperCase(),
    )}</span>`;
  }

  function iconButton(name, title, action, extra = "", key = "") {
    return `<button class="icon-btn ${extra}" type="button" title="${escapeHtml(title)}" aria-label="${escapeHtml(
      title,
    )}" data-action="${escapeHtml(action)}"${key ? ` data-key="${escapeHtml(key)}"` : ""}>${icon(name)}</button>`;
  }

  function parseIncoming(text) {
    try {
      const payload = JSON.parse(text);
      if (payload && payload.type === "state") {
        applyState(payload);
      } else if (payload && payload.type === "history") {
        historyEntries = Array.isArray(payload.entries) ? payload.entries : [];
        historyKey = payload.key || "";
        renderHistoryModal();
      } else if (payload && payload.type === "toast") {
        showToast(payload.message || "");
      } else if (payload && payload.type === "error") {
        showToast(payload.message || "操作失败", "error");
      }
    } catch (error) {
      showToast(`页面返回内容无法解析：${error.message || error}`, "error");
    }
  }

  function applyState(next) {
    const previousKey = api.apiKey;
    const hadResponse = Boolean(api.response);
    api.tree = Array.isArray(next.tree) ? next.tree : [];
    api.total = Number(next.total || 0);
    api.selected = next.selected || null;
    api.selectedKind = next.selectedKind || "none";
    api.apiKey = next.apiKey || null;
    api.detail = next.api || null;
    api.model = next.model || null;
    api.draft = next.draft || null;
    api.response = next.response || null;
    api.historyCount = Number(next.historyCount || 0);
    api.env = next.env || "默认环境";
    api.envs = Array.isArray(next.envs) ? next.envs : [];
    api.project = next.project || "";
    api.hint = next.hint || "";
    api.error = next.error || null;
    if (!collapsedReady) {
      for (const node of api.tree) {
        if (node.expandable && node.expanded === false) collapsed.add(node.key);
      }
      collapsedReady = true;
    }
    if (api.apiKey !== previousKey) {
      // 官方默认停在 Query，参数表也是截图中的主视图。
      activeTab = "query";
      responseTab = "pretty";
    }
    if (api.response && (!hadResponse || activeTab === "response")) {
      activeTab = "response";
    }
    if (api.apiKey && next.activeTab === "model") activeTab = "model";
    if (api.error) showToast(api.error, "error");
    renderAll();
  }

  function currentRowsKey() {
    if (activeTab === "header") return "headers";
    if (activeTab === "query") return "query";
    if (activeTab === "path") return "path";
    if (activeTab === "cookies") return "cookies";
    if (activeTab === "body") {
      if (api.draft && api.draft.bodyMode === "form-data") return "form";
      if (api.draft && api.draft.bodyMode === "urlencoded") return "urlencoded";
    }
    return "";
  }

  function currentTabName() {
    return activeTab === "cookies" ? "Cookie" : activeTab[0].toUpperCase() + activeTab.slice(1);
  }

  function renderAll() {
    // 实现计划：重建页面前记录接口树的滚动位置和分栏高度，绘制完成后恢复。
    const previousTree = document.getElementById("tree");
    const scrollTop = previousTree?.scrollTop ?? 0;
    const scrollLeft = previousTree?.scrollLeft ?? 0;
    const gridRows = document.getElementById("workspace")?.style.gridTemplateRows;
    const toolbar =
      mode === "manual"
        ? [
            iconButton("plus", "新建接口", "add-manual"),
            iconButton("folderPlus", "新建目录", "add-folder"),
            `<span class="sep"></span>`,
            iconButton("refresh", "刷新接口树", "refresh"),
            iconButton("expand", "全部展开", "expand-all"),
            iconButton("collapse", "全部折叠", "collapse-all"),
            `<span class="sep"></span>`,
            iconButton("cloud", "上传到 Apipost", "upload"),
            iconButton("cloudDown", "拉取云端接口", "pull"),
            iconButton("download", "导出 OpenAPI", "export-openapi"),
            iconButton("save", "导出 Markdown 文档", "export-markdown"),
          ].join("")
        : [
            iconButton("refresh", "刷新接口树", "refresh"),
            iconButton("search", "搜索接口", "focus-search"),
            iconButton("expand", "全部展开", "expand-all"),
            iconButton("collapse", "全部折叠", "collapse-all"),
            `<span class="sep"></span>`,
            iconButton("code", "生成 .http", "open-http"),
            iconButton("cloud", "上传到 Apipost", "upload"),
            iconButton("download", "导出 OpenAPI", "export-openapi"),
            iconButton("save", "导出 Markdown 文档", "export-markdown"),
            iconButton("share", "生成分享链接", "share"),
          ].join("");
    root.innerHTML = `
      <div class="app">
        <div class="topbar">
          ${toolbar}
          <span class="grow"></span>
          <button class="env-chip topbar-env" type="button" data-action="env-menu" title="切换调试环境">
            <span class="env-dot"></span>${escapeHtml(api.env)}
            ${icon("chevronDown")}
          </button>
          ${iconButton("gear", "全局参数设置", "debug-settings")}
        </div>
        <div class="workspace" id="workspace">
          <section class="tree-pane">
            <div class="tree-search">
              ${icon("search")}
              <input id="tree-search" type="search" spellcheck="false" autocomplete="off"
                value="${escapeHtml(query)}" placeholder="Find ${api.total} APIs" aria-label="搜索接口" />
              <span class="tree-count">${api.total}</span>
            </div>
            <div class="tree" id="tree"></div>
          </section>
          <div class="splitter" id="splitter" role="separator" aria-orientation="vertical" tabindex="0"></div>
          <section class="request-pane" id="request-pane"></section>
        </div>
        <div class="toast" id="toast"></div>
      </div>`;
    const workspace = document.getElementById("workspace");
    if (workspace && gridRows) workspace.style.gridTemplateRows = gridRows;
    renderTree();
    renderRequest();
    bindSplitter();
    const tree = document.getElementById("tree");
    if (tree) {
      tree.scrollTop = scrollTop;
      tree.scrollLeft = scrollLeft;
    }
  }

  // 实现计划：统一小写，将接口名称和地址拼接后逐字符向后匹配。
  function matchesOrdered(text, needle) {
    const lower = text.toLowerCase();
    let start = 0;
    for (const wanted of needle) {
      const index = lower.indexOf(wanted, start);
      if (index === -1) return false;
      start = index + wanted.length;
    }
    return true;
  }

  function treeNodeMatches(node, needle) {
    if (node.kind === "api") {
      const name = node.searchName ?? node.label ?? "";
      if (matchesOrdered(`${name} ${node.path ?? ""}`, needle)) {
        return true;
      }
    }
    return [node.label, node.detail, node.method, node.path]
      .filter(Boolean)
      .some((value) => String(value).toLowerCase().includes(needle));
  }

  function visibleTree() {
    const needle = query.trim().toLowerCase();
    if (!needle) {
      const visible = new Set();
      for (const node of api.tree) {
        if (node.parent && (!visible.has(node.parent) || collapsed.has(node.parent))) continue;
        visible.add(node.key);
      }
      return api.tree.filter((node) => visible.has(node.key));
    }
    const byKey = new Map(api.tree.map((node) => [node.key, node]));
    const keep = new Set();
    for (const node of api.tree) {
      if (!treeNodeMatches(node, needle)) continue;
      let current = node;
      while (current && !keep.has(current.key)) {
        keep.add(current.key);
        current = current.parent ? byKey.get(current.parent) : null;
      }
    }
    return api.tree.filter((node) => keep.has(node.key));
  }

  function nodeIcon(node) {
    if (node.kind === "api") return methodBadge(node.method);
    if (node.kind === "module") return icon("module");
    if (node.kind === "package") return icon("package");
    if (node.kind === "class") return icon("class");
    return icon("folder");
  }

  function renderTree() {
    const host = document.getElementById("tree");
    if (!host) return;
    const totalNode = document.querySelector(".tree-count");
    if (totalNode) totalNode.textContent = String(api.total);
    const search = document.getElementById("tree-search");
    if (search) search.placeholder = `Find ${api.total} APIs`;
    const nodes = visibleTree();
    if (!nodes.length) {
      host.innerHTML = `<div class="tree-empty">
        ${icon(api.error ? "close" : "search")}
        <span>${escapeHtml(api.error || (query ? "没有匹配的接口" : "没有扫描到接口，点刷新重试"))}</span>
        ${query ? `<button type="button" data-action="clear-search">清除搜索</button>` : ""}
      </div>`;
      return;
    }
    const parentKeys = new Set(nodes.map((node) => node.parent));
    host.innerHTML = nodes
      .map((node) => {
        const hasChildren = parentKeys.has(node.key);
        const isCollapsed = collapsed.has(node.key);
        const twisty =
          hasChildren && node.expandable
            ? `<button class="twisty" type="button" data-action="toggle-node" data-key="${escapeHtml(
                node.key,
              )}" title="${isCollapsed ? "展开" : "折叠"}">${icon(isCollapsed ? "chevronRight" : "chevronDown")}</button>`
            : `<span class="twisty"></span>`;
        const selected = api.selected === node.key ? " selected" : "";
        return `<div class="tree-row${selected} ${node.deprecated ? "deprecated" : ""}" data-node-key="${escapeHtml(
          node.key,
        )}" data-node-kind="${escapeHtml(node.kind)}" style="padding-left:${6 + Number(node.depth || 0) * 16}px">
          ${twisty}
          <span class="item-icon">${nodeIcon(node)}</span>
          <span class="label">${escapeHtml(node.label)}</span>
          <span class="detail">${escapeHtml(node.detail || "")}</span>
        </div>`;
      })
      .join("");
  }

  function ensureRows(rowsKey) {
    if (!api.draft) return [];
    if (!Array.isArray(api.draft[rowsKey])) api.draft[rowsKey] = [];
    const rows = api.draft[rowsKey];
    const last = rows.at(-1);
    if (!last || last.key || last.value) rows.push(blankRow());
    return rows;
  }

  function blankRow() {
    return {
      key: "",
      value: "",
      type: "string",
      required: false,
      description: "",
      file: false,
      enabled: true,
    };
  }

  function inputCell(index, field, value, placeholder, extra = "") {
    return `<input type="text" spellcheck="false" autocomplete="off" data-row="${index}" data-field="${field}"
      value="${escapeHtml(value || "")}" placeholder="${escapeHtml(placeholder || "")}" ${extra} />`;
  }

  function typeCell(index, value) {
    const types = ["string", "integer", "number", "boolean", "array", "object", "file"];
    return `<select data-row="${index}" data-field="type">${types
      .map((type) => `<option value="${type}"${value === type ? " selected" : ""}>${type}</option>`)
      .join("")}</select>`;
  }

  function rowHtml(row, index, rowsKey) {
    const valueCell =
      row.file
        ? `<div class="file-value"><span>${escapeHtml(
            row.value ? row.value.split("/").at(-1) : "选择文件",
          )}</span><button type="button" data-action="select-file" data-row="${index}" title="选择项目内文件">${icon(
            "folder",
          )}</button></div>`
        : inputCell(index, "value", row.value, "参数值");
    return `<tr data-row-key="${rowsKey}" data-row-index="${index}">
      <td class="check"><input type="checkbox" data-row="${index}" data-field="enabled" ${
        row.enabled !== false ? "checked" : ""
      } aria-label="启用参数" /></td>
      <td class="name">${inputCell(index, "key", row.key, "参数名")}</td>
      <td class="value">${valueCell}</td>
      <td class="type">${typeCell(index, row.type || "string")}</td>
      <td class="required"><label class="required-check"><input type="checkbox" data-row="${index}" data-field="required" ${
        row.required ? "checked" : ""
      } /><span>${row.required ? "必须" : "—"}</span></label></td>
      <td class="description">${inputCell(index, "description", row.description, "参数说明")}</td>
      <td class="delete"><button class="delete-btn" type="button" data-action="delete-row" data-row="${index}" title="删除">${icon(
        "trash",
      )}</button></td>
    </tr>`;
  }

  function rowsTable(rowsKey) {
    const rows = ensureRows(rowsKey);
    return `<div class="table-wrap">
      <table class="param-table">
        <colgroup>
          <col class="col-check" /><col class="col-name" /><col class="col-value" />
          <col class="col-type" /><col class="col-required" /><col class="col-description" /><col class="col-delete" />
        </colgroup>
        <thead><tr>
          <th class="check"><input id="check-all" type="checkbox" title="全选/全不选" /></th>
          <th>参数名</th><th>参数值</th><th>类型</th><th>是否必须</th><th>描述</th><th></th>
        </tr></thead>
        <tbody id="param-body">${rows.map((row, index) => rowHtml(row, index, rowsKey)).join("")}</tbody>
      </table>
    </div>`;
  }

  function compactRowHtml(row, index) {
    return `<tr data-row-key="compact" data-row-index="${index}">
      <td class="check"><input type="checkbox" data-row="${index}" data-field="enabled" ${
        row.enabled !== false ? "checked" : ""
      } aria-label="启用参数" /></td>
      <td class="name">${inputCell(index, "key", row.key, "参数名")}</td>
      <td class="value">${inputCell(index, "value", row.value, "参数值")}</td>
      <td class="delete"><button class="delete-btn" type="button" data-action="delete-row" data-row="${index}" title="删除">${icon(
        "trash",
      )}</button></td>
    </tr>`;
  }

  function compactRowsTable(rowsKey) {
    const rows = ensureRows(rowsKey);
    return `<div class="table-wrap">
      <table class="param-table compact-table">
        <colgroup><col class="col-check" /><col class="col-name" /><col class="col-value" /><col class="col-delete" /></colgroup>
        <thead><tr><th class="check"><input id="check-all" type="checkbox" title="全选/全不选" /></th>
          <th>参数名</th><th>参数值</th><th></th></tr></thead>
        <tbody id="param-body">${rows.map((row, index) => compactRowHtml(row, index)).join("")}</tbody>
      </table>
    </div>`;
  }

  function displayUrl() {
    if (!api.detail || !api.draft) return "";
    let path = api.detail.path || "";
    for (const row of api.draft.path || []) {
      if (row.enabled !== false && row.key) path = path.replaceAll(`{${row.key}}`, row.value || `{${row.key}}`);
    }
    const env = (api.envs || []).find((item) => item.name === api.env);
    const prefix = env && env.prefix ? env.prefix : api.draft.host || "";
    const queryRows = (api.draft.query || []).filter(
      (row) => row.enabled !== false && row.key && (row.value || row.required),
    );
    const search = queryRows.length
      ? `?${queryRows.map((row) => `${encodeURIComponent(row.key)}=${encodeURIComponent(row.value || "")}`).join("&")}`
      : "";
    return `${String(prefix).replace(/\/+$/, "")}${path}${search}`;
  }

  function renderRequest() {
    const host = document.getElementById("request-pane");
    if (!host) return;
    if (!api.detail || !api.draft) {
      host.innerHTML = `<div class="request-empty">
        <div class="empty-art">${icon("play")}</div>
        <div class="empty-title">选择一个接口开始调试</div>
        <div class="empty-sub">${escapeHtml(api.hint || "接口参数会显示在这里")}</div>
      </div>`;
      return;
    }
    const tabs = [
      ["header", "Header"],
      ["query", "Query"],
      ["path", "Path"],
      ["body", "Body"],
      ["cookies", "Cookie"],
      ["response", "Response"],
      ["model", "模型"],
    ];
    host.innerHTML = `
      <div class="request-actions">
        ${iconButton("play", "发送", "send")}
        ${iconButton("cloud", "上传当前接口", "upload")}
        ${iconButton("save", "保存请求", "save-request")}
        ${iconButton("record", "保存记录", "save-record")}
        ${iconButton("history", `发送历史（${Number(api.historyCount || 0)}）`, "history")}
        <span class="grow"></span>
        ${iconButton("copy", "复制响应", "copy-response")}
        ${iconButton("download", "保存响应", "download-response")}
        ${iconButton("code", "生成 .http", "open-http")}
        ${iconButton("link", "复制完整URL", "copy-url")}
        ${iconButton("gear", "调试设置", "debug-settings")}
      </div>
      <div class="url-row">
        <span class="method-box ${methodClass(api.detail.method)}">${escapeHtml(api.detail.method)}</span>
        <input class="url-input" id="url-input" type="text" spellcheck="false" autocomplete="off"
          value="${escapeHtml(displayUrl())}" title="完整请求地址" />
        <button class="send-btn" type="button" data-action="send">${icon("play")}<span>发送</span></button>
        <button class="upload-btn" type="button" data-action="upload" title="上传当前接口">${icon("cloud")}<span>上传</span></button>
      </div>
      <div class="tabs" role="tablist">
        ${tabs
          .map(
            ([id, label]) =>
              `<button class="tab${activeTab === id ? " active" : ""}" type="button" role="tab"
                data-action="tab" data-tab="${id}" aria-selected="${activeTab === id}">${label}</button>`,
          )
          .join("")}
      </div>
      <div class="content" id="request-content">${renderRequestContent()}</div>`;
  }

  function renderRequestContent() {
    if (activeTab === "response") return renderResponse();
    if (activeTab === "body") return renderBody();
    if (activeTab === "model") return renderModel();
    const rowsKey = currentRowsKey();
    if (!rowsKey) return `<div class="empty">当前页签没有参数</div>`;
    if (activeTab === "header" || activeTab === "cookies") return compactRowsTable(rowsKey);
    return rowsTable(rowsKey);
  }

  function renderModelFields(model) {
    const fields = Array.isArray(model?.fields) ? model.fields : [];
    if (!fields.length) return `<div class="empty">没有可展开的字段</div>`;
    return `<table class="data-table model-fields">
      <thead><tr><th>字段</th><th>类型</th><th>必填</th><th>说明</th></tr></thead>
      <tbody>${fields
        .map(
          (field) => `<tr>
            <td class="mono">${escapeHtml(field.name || "")}</td>
            <td class="mono">${escapeHtml(field.type || "")}</td>
            <td>${field.required ? "是" : "—"}</td>
            <td>${escapeHtml(field.description || "")}</td>
          </tr>`,
        )
        .join("")}</tbody>
    </table>`;
  }

  function renderModelSection(title, model) {
    if (!model) return `<section class="model-section"><h4>${escapeHtml(title)}</h4><div class="empty">没有模型信息</div></section>`;
    const sample = JSON.stringify(model.sample ?? null, null, 2);
    return `<section class="model-section">
      <h4>${escapeHtml(title)} <span class="mono">${escapeHtml(model.type || "")}</span></h4>
      ${model.description ? `<p class="model-doc">${escapeHtml(model.description)}</p>` : ""}
      ${renderModelFields(model)}
      <details class="model-sample" open>
        <summary>示例 JSON</summary>
        <pre class="response-body">${escapeHtml(sample)}</pre>
      </details>
    </section>`;
  }

  function renderModel() {
    const model = api.model;
    if (!model) return `<div class="empty">当前接口没有请求/响应模型</div>`;
    return `<div class="model-view">
      ${renderModelSection("请求体模型", model.request)}
      ${renderModelSection("响应模型", model.response)}
    </div>`;
  }

  function modeChip(modeName, label) {
    return `<label class="mode-chip${api.draft.bodyMode === modeName ? " active" : ""}">
      <input type="radio" name="body-mode" value="${modeName}" ${api.draft.bodyMode === modeName ? "checked" : ""} />
      <span>${label}</span>
    </label>`;
  }

  function renderBody() {
    const draft = api.draft;
    const modes = `<div class="body-toolbar">
      <div class="mode-group">
        ${modeChip("none", "none")}
        ${modeChip("form-data", "form-data")}
        ${modeChip("urlencoded", "urlencoded")}
        ${modeChip("raw", "raw")}
      </div>
      ${
        draft.bodyMode === "raw"
          ? `<div class="raw-tools">
              <select id="raw-kind" aria-label="Raw 格式">
                ${[
                  ["json", "JSON"],
                  ["xml", "XML"],
                  ["html", "HTML"],
                  ["text", "Text"],
                ]
                  .map(
                    ([value, label]) =>
                      `<option value="${value}"${draft.rawKind === value ? " selected" : ""}>${label}</option>`,
                  )
                  .join("")}
              </select>
              <button class="format-btn" type="button" data-action="format-json" title="格式化 JSON">Format</button>
            </div>`
          : ""
      }
    </div>`;
    if (draft.bodyMode === "form-data" || draft.bodyMode === "urlencoded") {
      return `${modes}${rowsTable(draft.bodyMode === "form-data" ? "form" : "urlencoded")}`;
    }
    if (draft.bodyMode === "raw") {
      return `${modes}<textarea class="body-editor" id="body-editor" spellcheck="false"
        placeholder="请输入请求体">${escapeHtml(draft.body || "")}</textarea>`;
    }
    return `${modes}<div class="empty body-empty">
      <span>该请求不发送 Body</span>
    </div>`;
  }

  function statusClass(status) {
    const code = Number(status || 0);
    if (code >= 200 && code < 300) return "status-ok";
    if (code >= 300 && code < 400) return "status-warn";
    return "status-bad";
  }

  function byteText(size) {
    const bytes = Number(size || 0);
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }

  function renderResponse() {
    const response = api.response;
    if (!response) {
      return `<div class="empty response-empty">
        <div>还没有发送过请求，点「发送」查看响应</div>
      </div>`;
    }
    const subTabs = [
      ["pretty", "Pretty"],
      ["raw", "Raw"],
      ["preview", "Preview"],
      ["headers", "Headers"],
      ["cookies", "Cookie"],
    ];
    let body = "";
    if (responseTab === "pretty") body = `<pre class="response-body">${escapeHtml(response.pretty || response.body || "")}</pre>`;
    else if (responseTab === "raw") body = `<pre class="response-body">${escapeHtml(response.body || "")}</pre>`;
    else if (responseTab === "preview") body = renderPreview(response);
    else if (responseTab === "headers") body = renderHeaders(response);
    else body = renderCookies(response);
    return `<div class="response-view">
      <div class="response-summary">
        <span class="response-status ${statusClass(response.status)}">${escapeHtml(
          `${response.status} ${response.statusText || ""}`.trim(),
        )}</span>
        <span>${byteText(response.size)}</span>
        <span class="grow"></span>
        <button type="button" class="subtle-btn" data-action="copy-response">${icon("copy")}复制</button>
        <button type="button" class="subtle-btn" data-action="download-response">${icon("download")}保存</button>
      </div>
      <div class="response-subtabs">
        ${subTabs
          .map(
            ([id, label]) =>
              `<button class="response-subtab${responseTab === id ? " active" : ""}" type="button"
                data-action="response-tab" data-tab="${id}">${label}</button>`,
          )
          .join("")}
      </div>
      <div class="response-content">${body}</div>
    </div>`;
  }

  function renderPreview(response) {
    const body = String(response.body || "");
    const contentTypeHeader = (response.headers || []).find(
      (header) => String(header.name).toLowerCase() === "content-type",
    );
    const contentType = contentTypeHeader ? String(contentTypeHeader.value) : "";
    if (contentType.includes("text/html") || /^\s*</.test(body)) {
      return `<iframe class="html-preview" sandbox="" srcdoc="${escapeHtml(body)}"></iframe>`;
    }
    if (contentType.startsWith("image/")) {
      return `<div class="empty">图片响应已在 Raw 中显示为二进制文本，当前宿主暂不支持内联预览</div>`;
    }
    return `<pre class="response-body">${escapeHtml(response.pretty || body)}</pre>`;
  }

  function renderHeaders(response) {
    const headers = response.headers || [];
    return `<table class="data-table">
      <thead><tr><th>Header</th><th>值</th></tr></thead>
      <tbody>${headers
        .map(
          (header) =>
            `<tr><td>${escapeHtml(header.name)}</td><td class="mono">${escapeHtml(header.value)}</td></tr>`,
        )
        .join("")}</tbody>
    </table>`;
  }

  function renderCookies(response) {
    const rows = (response.headers || [])
      .filter((header) => String(header.name).toLowerCase() === "set-cookie")
      .map((header) => String(header.value || ""));
    if (!rows.length) return `<div class="empty">没有 Set-Cookie</div>`;
    return `<table class="data-table"><thead><tr><th>Cookie</th></tr></thead><tbody>${rows
      .map((value) => `<tr><td class="mono">${escapeHtml(value)}</td></tr>`)
      .join("")}</tbody></table>`;
  }

  function renderHistoryModal() {
    closeContextMenu();
    const old = document.getElementById("history-mask");
    if (old) old.remove();
    const rows = historyEntries.length
      ? historyEntries
          .map(
            (entry) => `<div class="history-row">
              <span class="status-pill ${statusClass(entry.status)}">${escapeHtml(String(entry.status))}</span>
              <div class="history-main">
                <div class="history-title">${methodBadge(entry.method)}<span>${escapeHtml(entry.url)}</span></div>
                <div class="history-meta">${escapeHtml(entry.time)} · ${escapeHtml(entry.statusText || "")}</div>
              </div>
              <button type="button" class="subtle-btn" data-action="history-restore" data-index="${entry.index}">
                ${icon("refresh")}回填
              </button>
              <button type="button" class="subtle-btn" data-action="history-copy" data-index="${entry.index}">
                ${icon("copy")}复制
              </button>
            </div>`,
          )
          .join("")
      : `<div class="empty">还没有发送记录</div>`;
    document.body.insertAdjacentHTML(
      "beforeend",
      `<div class="modal-mask" id="history-mask">
        <div class="modal history-modal" role="dialog" aria-modal="true" aria-label="发送历史">
          <div class="modal-head"><span>发送历史</span><button class="icon-btn" type="button" data-action="close-history">${icon(
            "close",
          )}</button></div>
          <div class="modal-body">${rows}</div>
        </div>
      </div>`,
    );
  }

  function closeHistory() {
    const host = document.getElementById("history-mask");
    if (host) host.remove();
  }

  function showContextMenu(x, y, items) {
    closeContextMenu();
    const menu = document.createElement("div");
    menu.className = "context-menu";
    menu.id = "context-menu";
    menu.innerHTML = items
      .map((item) =>
        item === "-"
          ? `<div class="menu-sep"></div>`
          : `<button type="button" data-action="${escapeHtml(item.action)}"${
              item.key ? ` data-key="${escapeHtml(item.key)}"` : ""
            }${item.row !== undefined ? ` data-row="${item.row}"` : ""}${item.disabled ? " disabled" : ""}>${
              item.icon ? icon(item.icon) : ""
            }<span>${escapeHtml(item.label)}</span></button>`,
      )
      .join("");
    document.body.appendChild(menu);
    const rect = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(6, Math.min(x, window.innerWidth - rect.width - 6))}px`;
    menu.style.top = `${Math.max(6, Math.min(y, window.innerHeight - rect.height - 6))}px`;
    contextMenu = menu;
  }

  function closeContextMenu() {
    if (contextMenu) contextMenu.remove();
    contextMenu = null;
  }

  function nodeByKey(key) {
    return api.tree.find((node) => node.key === key);
  }

  function openNodeMenu(node, x, y) {
    const items = [];
    if (node.kind === "api") {
      items.push({ label: "调试接口", action: "select-node", icon: "play", key: node.key });
      if (mode !== "manual") {
        items.push({ label: "跳到源码", action: "open-source", icon: "code", key: node.key });
      }
      items.push({ label: "生成 .http", action: "open-http", icon: "link", key: node.key });
      items.push({ label: "上传到 Apipost", action: "upload", icon: "cloud", key: node.key });
      items.push({ label: "上传或更新到 Apipost", action: "upload-update", icon: "cloud", key: node.key });
      items.push({ label: "查看接口模型", action: "preview-model", icon: "eye", key: node.key });
      items.push({ label: "导出 OpenAPI", action: "export-openapi", icon: "download", key: node.key });
      items.push({ label: "导出 Markdown", action: "export-markdown", icon: "save", key: node.key });
      items.push("-");
      items.push({ label: "复制完整URL", action: "copy-url", icon: "copy", key: node.key });
      items.push({ label: "复制URL", action: "copy-path", icon: "copy", key: node.key });
      items.push({ label: "复制全部URL", action: "copy-all-paths", icon: "copy", key: node.key });
      if (mode === "manual") {
        items.push("-");
        items.push({ label: "重命名", action: "rename-manual", icon: "code", key: node.key });
        items.push({ label: "删除", action: "remove-manual", icon: "trash", key: node.key });
      }
    } else if (mode === "manual") {
      items.push({ label: "新建接口", action: "add-manual", icon: "plus", key: node.key });
      items.push({ label: "新建目录", action: "add-folder", icon: "folderPlus", key: node.key });
      items.push("-");
      items.push({ label: "上传此目录", action: "upload", icon: "cloud", key: node.key });
      if (node.kind !== "root") {
        items.push("-");
        items.push({ label: "重命名", action: "rename-manual", icon: "code", key: node.key });
        items.push({ label: "删除", action: "remove-manual", icon: "trash", key: node.key });
      }
    } else {
      items.push({ label: "生成 .http", action: "open-http", icon: "link", key: node.key });
      items.push({ label: "上传到 Apipost", action: "upload", icon: "cloud", key: node.key });
      items.push({ label: "导出 OpenAPI", action: "export-openapi", icon: "download", key: node.key });
      items.push({ label: "导出 Markdown", action: "export-markdown", icon: "save", key: node.key });
      items.push("-");
      items.push({
        label: collapsed.has(node.key) ? "展开" : "折叠",
        action: "toggle-node",
        icon: collapsed.has(node.key) ? "chevronRight" : "chevronDown",
        key: node.key,
      });
    }
    showContextMenu(x, y, items);
  }

  function renderEnvironmentMenu(anchor) {
    const rect = anchor.getBoundingClientRect();
    const items = (api.envs || []).map((env) => ({
      label: env.name,
      action: "set-env",
      icon: env.name === api.env ? "play" : "",
      key: env.name,
    }));
    items.push("-");
    items.push({ label: "编辑环境设置…", action: "debug-settings", icon: "gear" });
    items.push({ label: "网络权限…", action: "permissions", icon: "link" });
    showContextMenu(rect.left, rect.bottom + 4, items);
  }

  function selectNode(key) {
    sendDraft(true);
    post({ op: "select", key });
  }

  function sendDraft(immediate = false) {
    if (!api.apiKey || !api.draft) return;
    window.clearTimeout(draftTimer);
    const flush = () => post({ op: "draft", key: api.apiKey, draft: api.draft });
    if (immediate) flush();
    else draftTimer = window.setTimeout(flush, 350);
  }

  function normalizeDraftRows() {
    if (!api.draft) return;
    for (const key of ["headers", "query", "path", "cookies", "form", "urlencoded"]) {
      if (Array.isArray(api.draft[key])) ensureRows(key);
    }
  }

  function updateLastBlankRow(rowsKey, index) {
    const rows = api.draft?.[rowsKey];
    if (!rows || index !== rows.length - 1) return;
    const row = rows[index];
    if (!row || (!row.key && !row.value)) return;
    rows.push(blankRow());
    const body = document.getElementById("param-body");
    if (body) {
      const html =
        activeTab === "header" || activeTab === "cookies"
          ? compactRowHtml(rows.at(-1), rows.length - 1)
          : rowHtml(rows.at(-1), rows.length - 1, rowsKey);
      body.insertAdjacentHTML("beforeend", html);
    }
  }

  function rowsForTab() {
    const rowsKey = currentRowsKey();
    return { rowsKey, rows: rowsKey && Array.isArray(api.draft?.[rowsKey]) ? api.draft[rowsKey] : [] };
  }

  function deleteRow(index) {
    const { rowsKey, rows } = rowsForTab();
    if (!rowsKey || index < 0 || index >= rows.length) return;
    rows.splice(index, 1);
    ensureRows(rowsKey);
    sendDraft();
    renderRequest();
  }

  function toggleAllRows(checked) {
    const { rows } = rowsForTab();
    for (const row of rows) row.enabled = checked;
    sendDraft();
    renderRequestContentRefresh();
    syncUrlInput();
  }

  function renderRequestContentRefresh() {
    const host = document.getElementById("request-content");
    if (host) host.innerHTML = renderRequestContent();
  }

  // 参数表编辑后同步地址栏预览，避免勾选/改值时 URL 仍停留在旧值。
  function syncUrlInput() {
    const input = document.getElementById("url-input");
    if (input && api.detail && api.draft) input.value = displayUrl();
  }

  function apiKeyForNode(key) {
    const nodeKey = key || api.selected;
    if (!nodeKey) return api.apiKey || "";
    if (nodeKey === api.selected && api.apiKey) return api.apiKey;
    const node = api.tree.find((item) => item.key === nodeKey);
    if (node) return node.apiKey || "";
    return nodeKey.startsWith("e:") || nodeKey.startsWith("manual:") ? nodeKey : "";
  }

  function handleAction(action, target) {
    const key = target.dataset.key || api.selected;
    switch (action) {
      case "refresh":
        closeHistory();
        post({ op: "refresh" });
        break;
      case "focus-search":
        document.getElementById("tree-search")?.focus();
        break;
      case "expand-all":
        collapsed.clear();
        renderTree();
        break;
      case "collapse-all":
        for (const node of api.tree) if (node.expandable && api.tree.some((item) => item.parent === node.key)) collapsed.add(node.key);
        renderTree();
        break;
      case "toggle-node": {
        if (collapsed.has(key)) collapsed.delete(key);
        else collapsed.add(key);
        renderTree();
        break;
      }
      case "select-node":
        selectNode(key);
        break;
      case "send":
        sendDraft(true);
        post({ op: "send", key: api.apiKey, draft: api.draft });
        break;
      case "upload":
        post({ op: "upload", key: mode === "auto" && key === api.selected ? key : api.selected });
        break;
      case "upload-update":
        post({ op: "uploadUpdate", key });
        break;
      case "export-openapi":
      case "export-markdown": {
        const nodeKey = target.dataset.key || "";
        post({
          op: action === "export-openapi" ? "exportOpenApi" : "exportMarkdown",
          key: nodeKey || undefined,
        });
        break;
      }
      case "preview-model":
        if (!api.apiKey) {
          showToast("先选择一个接口", "error");
          break;
        }
        activeTab = "model";
        renderRequest();
        break;
      case "open-http":
        post({ op: "openHttp", key });
        break;
      case "open-source":
        post({ op: "openSource", key });
        break;
      case "copy-url":
      case "copy-path":
      case "copy-all-paths": {
        const apiKey = apiKeyForNode(key);
        if (!apiKey) {
          showToast("先选择一个接口", "error");
          break;
        }
        const op = { "copy-url": "copyUrl", "copy-path": "copyPath", "copy-all-paths": "copyAllPaths" }[action];
        post({ op, key: apiKey });
        break;
      }
      case "history":
        post({ op: "history", key: api.apiKey });
        break;
      case "history-restore": {
        const index = Number(target.dataset.index || 0);
        post({ op: "restoreHistory", key: historyKey || api.apiKey, index });
        closeHistory();
        break;
      }
      case "history-copy": {
        const index = Number(target.dataset.index || 0);
        const entry = historyEntries.find((item) => Number(item.index) === index);
        copyText(entry?.response || "");
        break;
      }
      case "close-history":
        closeHistory();
        break;
      case "save-request":
        sendDraft(true);
        post({ op: "saveRequest", key: api.apiKey, draft: api.draft });
        break;
      case "save-record":
        sendDraft(true);
        post({ op: "saveRecord", key: api.apiKey, draft: api.draft });
        break;
      case "copy-response":
        post({ op: "copyResponse", key: api.apiKey });
        break;
      case "download-response":
        post({ op: "downloadResponse", key: api.apiKey });
        break;
      case "debug-settings":
        post({ op: "settings", page: "debugging" });
        break;
      case "permissions":
        post({ op: "permissions" });
        break;
      case "settings":
        post({ op: "settings", page: "connection" });
        break;
      case "share":
        post({ op: "share" });
        break;
      case "pull":
        post({ op: "pull" });
        break;
      case "add-manual":
        post({ op: "addManual", key: target.dataset.key || api.selected });
        break;
      case "add-folder":
        post({ op: "addManualFolder", key: target.dataset.key || api.selected });
        break;
      case "rename-manual":
        post({ op: "renameManual", key });
        break;
      case "remove-manual":
        post({ op: "removeManual", key });
        break;
      case "delete-row":
        deleteRow(Number(target.dataset.row || 0));
        break;
      case "select-file":
        sendDraft(true);
        post({ op: "selectFile", key: api.apiKey, row: Number(target.dataset.row || 0), draft: api.draft });
        break;
      case "tab":
        activeTab = target.dataset.tab || "query";
        renderRequest();
        break;
      case "response-tab":
        responseTab = target.dataset.tab || "pretty";
        renderRequestContentRefresh();
        break;
      case "format-json":
        formatJson();
        break;
      case "env-menu":
        renderEnvironmentMenu(target);
        break;
      case "set-env":
        post({ op: "setEnv", name: key });
        break;
      case "clear-search":
        query = "";
        renderAll();
        break;
      default:
        break;
    }
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        showToast("已复制到剪贴板。");
      } else {
        const area = document.createElement("textarea");
        area.value = text;
        area.style.position = "fixed";
        area.style.opacity = "0";
        document.body.appendChild(area);
        area.select();
        document.execCommand("copy");
        area.remove();
        showToast("已复制到剪贴板。");
      }
    } catch (error) {
      showToast(`复制失败：${error.message || error}`, "error");
    }
  }

  function formatJson() {
    if (!api.draft || api.draft.rawKind !== "json") return;
    try {
      api.draft.body = JSON.stringify(JSON.parse(api.draft.body || "{}"), null, 2);
      const editor = document.getElementById("body-editor");
      if (editor) editor.value = api.draft.body;
      sendDraft();
    } catch (error) {
      showToast(`JSON 格式错误：${error.message || error}`, "error");
    }
  }

  function bindSplitter() {
    const splitter = document.getElementById("splitter");
    const workspace = document.getElementById("workspace");
    if (!splitter || !workspace) return;
    splitter.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      const rect = workspace.getBoundingClientRect();
        splitterStart = {
          rect,
          startY: event.clientY,
          top: workspace.querySelector(".tree-pane").getBoundingClientRect().height,
        };
      splitter.setPointerCapture(event.pointerId);
      document.body.classList.add("resizing");
      event.preventDefault();
    });
    splitter.addEventListener("pointermove", (event) => {
      if (!splitterStart) return;
      const { rect, startY, top } = splitterStart;
      const next = Math.max(110, Math.min(rect.height - 180, top + event.clientY - startY));
      workspace.style.gridTemplateRows = `${next}px 6px minmax(160px, 1fr)`;
    });
    const stop = () => {
      splitterStart = null;
      document.body.classList.remove("resizing");
    };
    splitter.addEventListener("pointerup", stop);
    splitter.addEventListener("pointercancel", stop);
  }

  document.addEventListener("click", (event) => {
    const actionTarget = event.target.closest("[data-action]");
    const treeRow = event.target.closest(".tree-row");
    if (actionTarget) {
      event.preventDefault();
      event.stopPropagation();
      const action = actionTarget.dataset.action || "";
      handleAction(action, actionTarget);
      if (action !== "env-menu") closeContextMenu();
      return;
    }
    if (treeRow) {
      selectNode(treeRow.dataset.nodeKey || "");
      closeContextMenu();
      return;
    }
    if (contextMenu && !event.target.closest("#context-menu")) closeContextMenu();
    if (event.target.id === "history-mask") closeHistory();
  });

  document.addEventListener("dblclick", (event) => {
    const treeRow = event.target.closest(".tree-row");
    if (!treeRow) return;
    const node = nodeByKey(treeRow.dataset.nodeKey || "");
    if (node && node.kind === "api" && mode !== "manual") {
      selectNode(node.key);
      post({ op: "openSource", key: node.key });
    }
  });

  document.addEventListener("contextmenu", (event) => {
    const treeRow = event.target.closest(".tree-row");
    if (!treeRow) return;
    event.preventDefault();
    const node = nodeByKey(treeRow.dataset.nodeKey || "");
    if (!node) return;
    if (api.selected !== node.key) selectNode(node.key);
    openNodeMenu(node, event.clientX, event.clientY);
  });

  document.addEventListener("input", (event) => {
    const target = event.target;
    if (target.id === "tree-search") {
      query = target.value || "";
      renderTree();
      return;
    }
    if (target.id === "url-input") return;
    if (target.id === "body-editor") {
      api.draft.body = target.value;
      sendDraft();
      return;
    }
    if (target.id === "check-all") {
      toggleAllRows(target.checked);
      return;
    }
    const index = Number(target.dataset.row);
    const field = target.dataset.field;
    if (!Number.isInteger(index) || !field || !api.draft) return;
    const rowsKey = currentRowsKey();
    const rows = api.draft[rowsKey];
    const row = rows && rows[index];
    if (!row) return;
    if (field === "enabled" || field === "required") row[field] = Boolean(target.checked);
    else row[field] = target.value;
    const requiredLabel = target.closest(".required-check")?.querySelector("span");
    if (requiredLabel) requiredLabel.textContent = row.required ? "必须" : "—";
    if (field === "type") {
      row.file = target.value === "file";
      if (row.file) {
        renderRequestContentRefresh();
      }
    }
    updateLastBlankRow(rowsKey, index);
    syncUrlInput();
    sendDraft();
  });

  document.addEventListener("change", (event) => {
    const target = event.target;
    if (target.id === "raw-kind") {
      api.draft.rawKind = target.value;
      sendDraft();
      return;
    }
    if (target.name === "body-mode") {
      api.draft.bodyMode = target.value;
      sendDraft();
      renderRequest();
      return;
    }
    if (target.id === "url-input") {
      const value = target.value.trim();
      const path = String(api.detail.path || "");
      const index = path ? value.indexOf(path) : -1;
      if (index >= 0) api.draft.host = value.slice(0, index).replace(/\/+$/, "");
      else if (/^https?:\/\//.test(value)) api.draft.host = value.replace(/\/+$/, "");
      sendDraft(true);
      renderRequest();
    }
  });

  document.addEventListener("keydown", (event) => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "f") {
      event.preventDefault();
      document.getElementById("tree-search")?.focus();
    }
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter" && api.apiKey) {
      event.preventDefault();
      handleAction("send", document.createElement("button"));
    }
    if (event.key === "Escape") {
      closeContextMenu();
      closeHistory();
    }
  });

  window.addEventListener("resize", closeContextMenu);
  window.addEventListener("blur", closeContextMenu);

  if (window.openidea && typeof window.openidea.onMessage === "function") {
    window.openidea.onMessage(parseIncoming);
  }

  normalizeDraftRows();
  renderAll();
  post({ op: "ready" });
})();
