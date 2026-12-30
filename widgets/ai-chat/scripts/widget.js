"use strict";
const $ = (s, el = document) => el.querySelector(s);
const APPS = { claude: "Claude", agy: "Antigravity", desk: "Claude Chat" }; // desk: regular chats from the Claude app, read only
const KEY = "aichat";
const prefs = Object.assign({ claude: null, agy: null, on: ["claude"], speak: false, side: true }, load());
let models = { claude: [], agy: [] };
let projects = [];
let chat = null;
let busy = false;
let online = false;
let agyLinked = false;
let pending = []; // sent to a live chat, not in its transcript yet
let attachments = []; // waiting to be sent: { id, mediaType } for a picture, { id, name } for a file
let picking = false;
let pasting = false;
let snapping = false;
let choiceDraft = {}; // msgId -> { [qIndex]: Set<string> } for multi-question / multi-select
const MAX_IMAGES = 4;
let voicePhase = "idle";
let voiceTimer = 0;
let noticeTimer = 0;

function load() { try { return JSON.parse(localStorage.getItem(KEY)) || {}; } catch { return {}; } }
function store() { try { localStorage.setItem(KEY, JSON.stringify(prefs)); } catch { /* storage is off */ } }

// ---------- iCUE settings ----------
function setting(name, fallback) {
  try { const v = Function(`return typeof ${name} === "undefined" ? undefined : ${name}`)(); return v === undefined || v === null || v === "" ? fallback : v; } catch { return fallback; }
}
function applySettings() {
  document.documentElement.style.fontSize = ({ small: 24, large: 33 }[setting("textSize", "normal")] || 28) * (innerWidth >= 2000 ? 1.14 : 1) + "px";
  if (chat) renderMessages();
  sizeField();
}

// ---------- helper ----------
async function api(path, body) {
  let res;
  try {
    res = await fetch(AICHAT.base + "/api/" + path, {
      method: body ? "POST" : "GET",
      headers: { "X-Token": AICHAT.token, ...(body && { "Content-Type": "application/json" }) },
      body: body && JSON.stringify(body),
    });
  } catch {
    setOnline(false);
    throw new Error("The helper isn't running.");
  }
  if (!res.ok) throw new Error((await res.json().catch(() => ({}))).error || "Something went wrong. Try again.");
  return res;
}
const get = async (path, body) => (await api(path, body)).json();

function setOnline(v) {
  if (v === online) return;
  online = v;
  if (!v) { notice("The helper isn't running. Open Start and run AI Chat Helper. This reconnects by itself.", true, true); setTimeout(connect, 3000); }
}

async function connect() {
  try {
    const s = await get("state");
    models = { claude: s.claude, agy: s.agy };
    projects = s.projects;
    agyLinked = s.agyLinked;
    for (const app of ["claude", "agy"]) if (!models[app].some((m) => m.id === prefs[app])) prefs[app] = (models[app].find((m) => /neon-medium|sonnet/.test(m.id)) || models[app][0] || {}).id || null;
    prefs.on = prefs.on.filter((a) => models[a]);
    if (!prefs.on.length) prefs.on = ["claude"];
    chat = s.chat || (await get("chat/new", {})).chat;
    if (chat.live) chat.messages = chat.live.messages;
    online = true;
    hideNotice();
    renderAll();
    refreshSessions();
    if (chat.busy) watchBusy();
    followLive();
  } catch (e) {
    online = false;
    notice(/isn't running/.test(e.message) ? "The helper isn't running. Open Start and run AI Chat Helper. This reconnects by itself." : e.message, true, true);
    setTimeout(connect, 3000);
  }
}

// The widget was reloaded while an answer was still being written.
async function watchBusy() {
  busy = true; renderComposer();
  while (chat?.busy) {
    await new Promise((r) => setTimeout(r, 1500));
    try { const s = await get("state"); if (s.chat?.id !== chat.id) break; chat = s.chat; renderMessages(); } catch { break; }
  }
  busy = false; renderComposer();
}

// ---------- text ----------
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
function inline(s) {
  const tokens = [];
  const hold = (html) => `\uE000${tokens.push(html) - 1}\uE001`;
  // Tokenize code spans first so **bold with `code`** and links work across code spans.
  let txt = String(s || "").replace(/(``+)([\s\S]+?)\1|`([^`\n]+)`/g, (_, _d, dbl, sng) => {
    const raw = dbl !== undefined ? dbl.trim() : sng;
    return hold(`<code>${esc(raw)}</code>`);
  });
  // Pictures. The helper has already looked up each path and says which ones it can show.
  txt = txt.replace(/!\[([^\]\n]*)\]\(((?:[^()\n]|\([^()\n]*\))+)\)/g, (_, alt, ref) => hold(pictureHTML(pics[ref], alt)));
  txt = esc(txt);
  // Markdown links: keep clean link text (handles parentheses inside URLs like file:///... or wiki links).
  txt = txt.replace(/\[([^\]]+)\]\((?:[^()\s]|\([^()\s]*\))+\)/g, "$1");
  // Bold + italic, bold (** or __), strikethrough (~~), italic (* or _).
  txt = txt
    .replace(/\*\*\*([^\s*](?:[\s\S]*?[^\s*])?)\*\*\*/g, "<strong><em>$1</em></strong>")
    .replace(/\*\*([^\s*](?:[\s\S]*?[^\s*])?)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w])__([^\s_](?:[\s\S]*?[^\s_])?)__(?!\w)/g, "$1<strong>$2</strong>")
    .replace(/~~([^\s~](?:[\s\S]*?[^\s~])?)~~/g, "<del>$1</del>")
    .replace(/(^|[^\w*])\*([^\s*](?:[\s\S]*?[^\s*])?)\*(?![\w*])/g, "$1<em>$2</em>")
    .replace(/(^|[^\w])_([^\s_](?:[\s\S]*?[^\s_])?)_(?!\w)/g, "$1<em>$2</em>");
  return txt.replace(/\uE000(\d+)\uE001/g, (_, i) => tokens[+i]);
}
function stripChoices(src) {
  return String(src || "")
    .replace(/\r\n?/g, "\n")
    .replace(/\n*```choices\s*\n[\s\S]*?(?:```|$)/gi, "")
    .trim();
}
function parseChoicesBlock(src) {
  const m = String(src || "").replace(/\r\n?/g, "\n").match(/```choices\s*\n([\s\S]*?)```/i);
  if (!m) return null;
  try {
    const arr = JSON.parse(m[1].trim());
    if (!Array.isArray(arr)) return null;
    const labels = arr.map((x) => String(x || "").trim()).filter(Boolean).slice(0, 6);
    return labels.length >= 2 ? labels : null;
  } catch { return null; }
}
function inferChoices(text) {
  if (!text || !text.includes("?")) return null;
  // Strip fenced code blocks so code examples aren't mistaken for choices.
  const prose = text.replace(/```[\s\S]*?(?:```|$)/g, "").trim();
  if (!prose.includes("?")) return null;
  const lines = prose.split("\n").map((l) => l.trim()).filter(Boolean);
  // Look for a contiguous group of 2-5 numbered, lettered, or bold-bulleted options.
  const items = [];
  for (let i = lines.length - 1; i >= 0; i--) {
    const l = lines[i];
    const m = l.match(/^(?:(\d+)[.)]|([A-E])[.)]|[-*•]\s+\*\*([^*]+)\*\*\s*(?:[:—–-]\s*(.*))?)\s*(.*)$/);
    if (m) {
      let label = "";
      if (m[3]) label = m[3].trim();
      else {
        const rest = (m[5] || "").trim();
        const bold = rest.match(/^\*\*([^*]+)\*\*/);
        label = bold ? bold[1].trim() : rest.split(/\s*(?:[:—–]|\s-\s)\s*/)[0].replace(/[*_`]/g, "").trim();
      }
      if (label && label.length <= 56) items.unshift(label);
      else break;
    } else if (items.length) break;
  }
  if (items.length >= 2 && items.length <= 5) return items;
  // Direct yes/no question at the end of the reply.
  const tail = lines[lines.length - 1] || "";
  if (/\b(want me to|should i|would you like|do you want|shall i|ready to|sound good|go ahead|want to proceed|want to try|can i)\b[^.!?\n]*\?\s*$/i.test(tail)) {
    return ["Yes", "No"];
  }
  return null;
}

function splitTableRow(line) {
  return line.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
}

function markdown(src, found) {
  pics = found || {};
  const out = [];
  const text = stripChoices(src);
  // Split fenced code blocks (3+ backticks, allowing optional leading spaces).
  const parts = [];
  const re = /(^|\n)[ \t]*(`{3,})([^\n]*)\n([\s\S]*?)(?:\n[ \t]*\2[ \t]*(?=\n|$)|$)/g;
  let pos = 0, m;
  while ((m = re.exec(text))) {
    const start = m.index + m[1].length;
    if (start > pos) parts.push({ type: "text", val: text.slice(pos, start) });
    parts.push({ type: "code", val: m[4] });
    pos = re.lastIndex;
  }
  if (pos < text.length) parts.push({ type: "text", val: text.slice(pos) });

  for (const part of parts) {
    if (part.type === "code") {
      out.push(`<div class="codebox"><button class="copy-btn" type="button" data-copy-code="1">Copy</button><pre><code>${esc(part.val)}</code></pre></div>`);
      continue;
    }
    const lines = part.val.split("\n");
    let list = null, para = [], quote = [];
    const flush = () => {
      if (para.length) { out.push(`<p>${para.map(inline).join("<br>")}</p>`); para = []; }
      if (quote.length) { out.push(`<blockquote><p>${quote.map(inline).join("<br>")}</p></blockquote>`); quote = []; }
      if (list) {
        out.push(`<${list.tag}${list.tag === "ol" ? ` start="${list.start}"` : ""}>${list.items.map((it) => `<li${it.sub ? ' class="sub"' : ""}>${inline(it.text)}</li>`).join("")}</${list.tag}>`);
        list = null;
      }
    };
    const isTableSep = (l) => /^\s*\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(l || "");
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      if (!line.trim()) { flush(); continue; }
      if (/^\s*(?:[-*_]\s*){3,}$/.test(line)) { flush(); out.push("<hr>"); continue; }
      const head = line.match(/^\s*(#{1,6})\s+(.*)/);
      if (head) {
        flush();
        const tag = head[1].length <= 2 ? "h3" : "h4";
        out.push(`<${tag}>${inline(head[2].replace(/\s+#+\s*$/, ""))}</${tag}>`);
        continue;
      }
      if (line.includes("|") && isTableSep(lines[i + 1])) {
        flush();
        const hdr = splitTableRow(line);
        i += 2;
        const rows = [];
        while (i < lines.length && lines[i].trim() && lines[i].includes("|")) { rows.push(splitTableRow(lines[i])); i++; }
        i--;
        out.push(`<div class="tablewrap"><table><thead><tr>${hdr.map((c) => `<th>${inline(c)}</th>`).join("")}</tr></thead><tbody>${rows.map((r) => `<tr>${hdr.map((_, ci) => `<td>${inline(r[ci] || "")}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`);
        continue;
      }
      const qm = line.match(/^\s*>\s?(.*)/);
      if (qm) {
        if (para.length || list) flush();
        quote.push(qm[1]);
        continue;
      }
      const item = line.match(/^(\s*)(?:[-*+•]|(\d+)[.)])\s+(.*)/);
      if (item) {
        if (para.length || quote.length) flush();
        const tag = item[2] ? "ol" : "ul";
        const sub = item[1].length >= 2 && !!list;
        if (!list || (!sub && list.tag !== tag)) { flush(); list = { tag, start: +item[2] || 1, items: [] }; }
        list.items.push({ text: item[3], sub });
        continue;
      }
      if (quote.length) flush();
      if (list && /^\s{2,}/.test(line)) list.items[list.items.length - 1].text += " " + line.trim();
      else { if (list) flush(); para.push(line); }
    }
    flush();
  }
  return out.join("");
}
function ago(t) {
  const m = Math.floor((Date.now() - t) / 60000);
  return m < 1 ? "now" : m < 60 ? `${m} min ago` : m < 1440 ? `${Math.floor(m / 60)} h ago` : `${Math.floor(m / 1440)} d ago`;
}
const icon = (app) => `<svg class="ico ico-${app}"><use href="#i-${app}"/></svg>`;
const modelName = (app) => (models[app].find((m) => m.id === prefs[app]) || {}).name || "Not available";
const imageUrl = (id) => AICHAT.base + "/api/image/" + encodeURIComponent(id) + "?token=" + encodeURIComponent(AICHAT.token);

const FILE_ICON = '<svg><use href="#i-file"/></svg>';
// What a message carries: as the chat keeps it, and as the helper wants it.
function carried(list) {
  const images = list.filter((a) => !a.name).map((a) => a.id), files = list.filter((a) => a.name).map(({ id, name }) => ({ id, name }));
  const kept = { ...(images.length && { images }), ...(files.length && { files }) };
  return { kept, sent: { ...kept, ...(files.length && { files: files.map((f) => f.id) }) } };
}
function splitMessageImages(m) {
  const imgs = Array.isArray(m.images) ? [...m.images] : [];
  let text = String(m.text || "");
  text = text.replace(/\[Attached image:\s*[^\]]*[\\/]([0-9a-f-]{36}\.(?:png|jpg|webp|gif))\]/gi, (_, id) => {
    if (!imgs.includes(id)) imgs.push(id);
    return "";
  }).replace(/\n{3,}/g, "\n\n").trim();
  const files = (m.files || []).map((f) => f.name);
  text = text.replace(/\n*\[Attached file: [^\]\n]*[\\/]files[\\/][0-9a-f-]{36}[\\/]([^\]\n]+)\]/gi, (_, name) => { files.push(name); return ""; }).trim();
  if (/^Look at the attached (image|file)\(s\)\.$/.test(text) && (imgs.length || files.length)) text = "";
  return { text, imgs, files };
}

// ---------- pictures from the agent ----------
let pics = {}; // the pictures of the message being drawn: path as written -> { id, name } or { why, name }
const sizes = {}; // id -> [width, height] once seen, so a redraw doesn't make the chat jump
const NO_PICTURE = { missing: "This picture is no longer on your PC", big: "This picture is too big to show here", odd: "This file isn't a picture", web: "This picture isn't stored on your PC. Open the chat in its app to see it" };
function pictureHTML(p, alt) {
  const name = alt || p?.name || "Picture";
  if (!p) return `<span class="shot off"><b>${esc(name)}</b></span>`; // still being written
  if (!p.id) return `<span class="shot off"><b>${esc(name)}</b>${NO_PICTURE[p.why] || "This picture can't be shown"}</span>`;
  const size = sizes[p.id], tall = Math.min(320, Math.round(innerHeight * 0.45));
  const box = size ? `aspect-ratio:${size[0]}/${size[1]};width:${Math.round(Math.min(size[0], tall * size[0] / size[1]))}px` : `max-height:${tall}px`;
  return `<button class="shot" type="button" data-preview-img="${esc(p.id)}" aria-label="Enlarge ${esc(name)}"><img src="${esc(imageUrl(p.id))}" data-pic="${esc(p.id)}" data-name="${esc(name)}" alt="${esc(name)}" style="${box}"></button>`;
}
let atEnd = true; // the chat was at its end before a picture came in, so keep it there
document.addEventListener("load", (e) => {
  const img = e.target, id = img.dataset?.pic;
  if (!img.naturalWidth || !img.closest("#messages")) return;
  if (id) sizes[id] = [img.naturalWidth, img.naturalHeight];
  if (atEnd) $("#messages").scrollTop = 1e9;
}, true);
document.addEventListener("error", (e) => {
  if (e.target.dataset?.pic) e.target.parentElement.outerHTML = pictureHTML({ why: "missing" }, e.target.dataset.name);
}, true);

// ---------- render ----------
function renderAll() { renderHead(); renderMessages(true); renderComposer(); }

const inProject = () => chat.project && chat.project !== "No folder";
// Where this chat really lives. Always on screen, so it's clear whether the desktop app will see a message.
function place() {
  if (chat.live?.app === "desk") return { tag: "", text: { all: "From the Claude app. Read only", older: "Newer messages are in the Claude app", summary: "Only a summary is saved on this PC" }[chat.live.saved] };
  if (chat.live) {
    const app = chat.live.app === "claude" ? "Claude desktop" : "Antigravity app";
    if (!chat.live.connected) return { tag: "", text: chat.live.app === "claude" ? "Closed on your PC. Read only" : "Not linked. Read only" };
    return { tag: "LIVE", text: chat.live.needsYou ? `Needs you in ${app}` : `In ${app}` };
  }
  if (chat.copy) return { tag: "COPY", text: "Not in the desktop app" };
  return { tag: "WIDGET", text: inProject() ? `${chat.title || "New chat"} \u00b7 not in the desktop app` : "Not in the desktop app" };
}
const locked = () => !!chat.live && !chat.live.connected;
const modelLine = () => prefs.on.map(modelName).join(" + ");
function renderHead() {
  $("#projectName").textContent = inProject() ? chat.project : chat.title || "New chat";
  const at = place();
  $("#chatTitle").innerHTML = `${at.tag ? `<b class="tag ${at.tag.toLowerCase()}">${at.tag}</b>` : ""}${esc(at.text)}`;
  $(".who").hidden = $("#modelBtn").hidden = !!chat.live; // a live chat already has its own app and model
  const who = prefs.on.length > 1 ? "both" : prefs.on[0];
  for (const b of document.querySelectorAll("[data-who]")) b.setAttribute("aria-pressed", b.dataset.who === who);
  $("#modelBtn").textContent = who === "both" ? "Models" : modelName(who);
  $("#speakBtn").textContent = "Read aloud: " + (prefs.speak ? "on" : "off");
  $("#speakBtn").setAttribute("aria-pressed", prefs.speak);
  $("#input").placeholder = locked() ? "Read only" : "Message " + (chat.live ? APPS[chat.live.app] : who === "both" ? "both" : APPS[who]);
}

function choicesHTML(m, last) {
  if (m.live || m.error) return "";
  const interactive = last && !busy && !locked();
  if (Array.isArray(m.questions) && m.questions.length) {
    const multiStep = m.questions.length > 1 || m.questions.some((q) => q.multi);
    const draft = choiceDraft[m.id] || {};
    const blocks = m.questions.map((q, qi) => {
      const picked = draft[qi] || new Set();
      const opts = (q.options || []).map((o) => {
        const on = picked.has(o.label);
        const hasDesc = !!o.description;
        const attr = multiStep
          ? `data-q-toggle="${esc(m.id)}" data-qi="${qi}" data-label="${esc(o.label)}"`
          : `data-pick="${esc(o.label)}"`;
        return `<button class="choice${on ? " on" : ""}${hasDesc ? " has-desc" : ""}" type="button" ${attr}${interactive ? "" : " disabled"}><span>${esc(o.label)}</span>${hasDesc ? `<small>${esc(o.description)}</small>` : ""}</button>`;
      }).join("");
      return `<div class="qblock">${q.question || q.header ? `<div class="qtitle">${q.header ? `<small>${esc(q.header)}</small>` : ""}${esc(q.question || "")}</div>` : ""}<div class="qopts">${opts}</div></div>`;
    }).join("");
    const count = Object.values(draft).reduce((n, s) => n + s.size, 0);
    const submit = multiStep && interactive ? `<div><button class="btn primary" type="button" data-q-send="${esc(m.id)}"${count ? "" : " disabled"}>Send selection</button></div>` : "";
    return `<div class="choices">${blocks}${submit}</div>`;
  }
  if (!interactive) return "";
  const labels = parseChoicesBlock(m.text) || inferChoices(stripChoices(m.text));
  if (!labels) return "";
  return `<div class="choices"><div class="qopts">${labels.map((l) => `<button class="choice" type="button" data-pick="${esc(l)}">${esc(l)}</button>`).join("")}</div></div>`;
}

// The checklist Claude keeps while it works, as in Claude desktop.
const STEP = { completed: ["done", "Done"], in_progress: ["now", "Doing now"], pending: ["todo", "To do"] };
function planHTML(plan, working) {
  if (!plan) return "";
  return `<div class="plan${working ? " busy" : ""}">${plan.old ? `<p class="old">Plan from before your last message</p>` : plan.intro ? `<p>${esc(plan.intro)}</p>` : ""}<ul>${plan.items.map((i) => {
    const [cls, say] = STEP[i.status];
    return `<li class="${cls}"><svg role="img" aria-label="${say}"><use href="#i-${cls}"/></svg><span>${inline(i.text)}</span></li>`;
  }).join("")}</ul></div>`;
}
const deskActs = `<button class="btn" type="button" data-do="desk-open">${icon("desk")}Open in Claude</button><button class="btn" type="button" data-do="desk-copy">${icon("claude")}Reply in a copy</button>`;
function messageHTML(m, last) {
  if (m.role === "user") {
    const { text, imgs, files } = splitMessageImages(m);
    const pics = imgs.length ? `<div class="msg-imgs">${imgs.map((id) => `<img src="${esc(imageUrl(id))}" data-preview-img="${esc(id)}" alt="Attached image">`).join("")}</div>` : "";
    const docs = files.length ? `<div class="msg-files">${files.map((f) => `<span>${FILE_ICON}<b>${esc(f)}</b></span>`).join("")}</div>` : "";
    const cls = !text && (imgs.length || files.length) ? " img-only" : "";
    return `<div class="msg user${cls}">${pics}${docs}${esc(text)}${m.note ? `<small>${esc(m.note)}</small>` : ""}</div>`;
  }
  const other = m.app === "agy" ? "claude" : "agy";
  const done = m.error ? `<p class="err">${esc(m.error)}</p>` : m.stopped ? `<p class="dim">Stopped.</p>` : "";
  const wait = m.live && !m.text ? `<p class="wait">${esc(m.status || "Thinking")}</p>` : "";
  const cleanText = stripChoices(m.text);
  const copy = !m.live && cleanText ? `<button class="copy-btn" type="button" data-copy-msg="${esc(m.id)}">Copy</button>` : "";
  const sent = m.sent?.length ? `<div class="shots">${m.sent.map((p) => pictureHTML(p)).join("")}</div>` : "";
  const picks = choicesHTML(m, last);
  const acts = last && !m.live && cleanText ? `<div class="acts"><button class="btn" type="button" data-say="${m.id}">Read aloud</button>${chat.live?.app === "desk" ? deskActs : ""}<button class="btn" type="button" data-ask="${other}">${icon(other)}Ask ${APPS[other]} about this</button></div>` : "";
  const model = m.name && m.name !== APPS[m.app] ? `<span>${esc(m.name)}</span>` : "";
  return `<div class="msg" data-id="${m.id}" data-app="${m.app}"><div class="from">${icon(m.app)}${last || m.live ? `<canvas data-buddy="${m.app}" width="51" height="51"></canvas>` : ""}<b>${APPS[m.app]}</b>${model}${copy}</div><div class="body">${markdown(m.live ? m.text.replace(/!\[[^\]\n]*(\](\([^)\n]*)?)?$/, "") : m.text, m.pics)}${sent}${planHTML(m.plan, true)}${wait}${done}</div>${picks}${acts}</div>`;
}

function renderMessages(toEnd) {
  const box = $("#messages");
  const near = toEnd || box.scrollHeight - box.scrollTop - box.clientHeight < 120;
  if (!chat.messages.length && chat.live?.app === "desk") {
    box.innerHTML = `<div class="hello"><p>Nothing saved for this chat yet</p><p>Open it in Claude and its messages show up here.</p><div class="acts"><button class="btn" type="button" data-do="desk-open">${icon("desk")}Open in Claude</button></div></div>`;
    showLatest();
    return;
  }
  if (!chat.messages.length && !pending.length) {
    const ideas = inProject() ? ["Explain this project simply", "What should I work on next?", "Look for likely bugs"] : [];
    box.innerHTML = `<div class="hello"><p>${inProject() ? `Ask about ${esc(chat.project)}` : "What do you want to ask?"}</p><p>${chat.live ? "Your first message starts a new chat in the Antigravity app." : inProject() ? "They can read this project's files but can't change them." : "Type below, or tap Talk and speak."}</p>${chat.live ? "" : `<p>This chat stays in the widget. To talk to one that is open in Claude desktop, pick it from your chats.</p>`}
      <div class="acts">${ideas.map((t) => `<button class="btn" type="button" data-idea="${esc(t)}">${esc(t)}</button>`).join("") || `<button class="btn" type="button" data-do="project">Ask about a project</button><button class="btn only-narrow" type="button" data-do="replies">See your chats</button>`}</div></div>`;
    box.scrollTop = 0;
    showLatest();
    return;
  }
  const list = chat.live ? [...chat.messages, ...pending, ...(chat.live.working ? [{ id: "live", role: "assistant", app: chat.live.app, text: "", live: true, status: (pending.at(-1) || chat.messages.at(-1))?.role === "user" ? "Working on your message" : "Working", plan: chat.live.plan }] : [])] : chat.messages;
  const lastUser = list.findLastIndex((m) => m.role === "user");
  let html = "";
  for (let i = 0; i < list.length; i++) {
    const m = list[i], next = list[i + 1];
    const one = (m, i) => messageHTML(m, chat.live ? i === list.length - 1 : i > lastUser || i === list.length - 1);
    // Two answers to the same question sit side by side where there's room.
    if (m.role !== "user" && next && next.role !== "user" && next.app !== m.app) { html += `<div class="pair">${one(m, i)}${one(next, i + 1)}</div>`; i++; }
    else html += one(m, i);
  }
  if (chat.live?.plan && !chat.live.working) html += `<div class="msg">${planHTML(chat.live.plan)}</div>`;
  box.innerHTML = html;
  atEnd = near;
  if (near) box.scrollTop = box.scrollHeight;
  showLatest();
}
// ---------- characters ----------
const doneAt = {}; // app -> when it last finished a reply
let touchedAt = Date.now();
function buddyState(app) {
  if (!online || locked()) return "sleep";
  if (voicePhase === "listening") return "listen";
  const m = chat.messages.findLast((x) => x.live && x.app === app);
  if (m) return m.text ? "talk" : "work";
  if (chat.live?.app === app && chat.live.working) return "work";
  if (Date.now() - (doneAt[app] || 0) < 2500) return "happy";
  return Date.now() - touchedAt > 180000 ? "sleep" : "idle";
}
// They stand in the empty corner of the chat. If text needs that corner, they move into the reply headings instead.
function placeBuddies() {
  const el = $("#buddies"), stage = $("#stage"), on = setting("characters", true) !== false && !!chat;
  const apps = !on ? [] : chat.live ? [chat.live.app] : prefs.on;
  const cell = Math.max(5, Math.min(9, Math.floor(stage.clientHeight / 60)));
  const want = apps.join() + cell;
  if (el.dataset.want !== want) {
    el.dataset.want = want;
    el.innerHTML = apps.map((a) => `<canvas data-buddy="${a}" width="${cell * 17}" height="${cell * 17}"></canvas>`).join("");
  }
  const at = el.getBoundingClientRect(), top = stage.getBoundingClientRect().top;
  const room = $("#latestBtn").hidden && at.top >= top && ![...document.querySelectorAll("#messages .msg, #messages .hello")].some((x) => { const r = x.getBoundingClientRect(); return r.right + 16 > at.left && r.bottom + 16 > at.top && r.top < at.bottom; });
  el.style.visibility = room ? "" : "hidden";
  stage.classList.toggle("tight", on && !room);
  tickBuddies(buddyState, false);
}

// ---------- working chats in the list ----------
// The app's own character runs along the row and lays down a trail of characters that burns out behind it.
const TRAIL = "%#*+=-:.", RUN = { cell: 12, size: 34, h: 38 };
const runners = {}; // app -> small canvas its character is drawn on
function drawRunners(t) {
  for (const c of document.querySelectorAll("canvas[data-run]")) {
    const width = c.clientWidth;
    if (!width) continue;
    const dpr = devicePixelRatio || 1, app = c.dataset.run, g = c.getContext("2d"), who = setting("characters", true) !== false;
    if (c.width !== Math.round(width * dpr)) { c.width = Math.round(width * dpr); c.height = RUN.h * dpr; }
    const cols = Math.floor(width / RUN.cell), body = who ? Math.ceil(RUN.size / RUN.cell) : 0, last = Math.max(1, cols - body);
    // There and back. Each row starts somewhere else, so two of them don't march in step.
    const step = (t + c.dataset.at * 17) % (last * 2), right = step < last, at = right ? step : last * 2 - step;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, width, RUN.h);
    g.font = '700 20px "Cascadia Mono", "Cascadia Code", Consolas, monospace';
    g.textBaseline = "middle";
    const [hot, cold] = app === "agy" ? ["#4fe3ff", "#1d5f6e"] : ["#ff914d", "#7a3a1c"];
    for (let x = 0; x < cols; x++) {
      if (who && x >= at && x < at + body) continue;
      const behind = right ? at - x : x - at - body + 1; // 1 is right at its heels
      const i = behind > 0 ? Math.floor((behind - 1) * 0.6 + ((x * 7 + t) % 3) * 0.5) : 99, lit = i < TRAIL.length;
      g.fillStyle = i < 3 ? hot : lit ? cold : "#5a1614";
      g.globalAlpha = i < 1 ? 1 : i < 5 ? 0.9 : lit ? 0.8 : 1;
      g.fillText(lit ? TRAIL[i] : "\u00b7", x * RUN.cell, RUN.h / 2 + 4);
    }
    g.globalAlpha = 1;
    if (!who) continue;
    const b = runners[app] || (runners[app] = Object.assign(document.createElement("canvas"), { width: RUN.size, height: RUN.size }));
    b.dataset.buddy = app;
    drawBuddy(b, right ? "runright" : "runleft", t);
    g.imageSmoothingEnabled = false;
    g.drawImage(b, at * RUN.cell, 2);
  }
}

function showLatest() {
  const box = $("#messages");
  $("#latestBtn").hidden = atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 160;
  placeBuddies();
}

// ---------- ASCII gradient ----------
// Fills the space around the conversation. Text always sits on a solid block, so it never runs through the characters.
const RAMP = [["#3d0907", ".:"], ["#5f110d", ":-"], ["#851a14", "=+"], ["#b3261d", "+*"], ["#e23a2f", "*#"], ["#ff7a5c", "#%"]];
const field = { cols: 0, rows: 0, w: 0, h: 20, y0: 0, dpr: 1, glyphs: null, seen: null, wave: null };
function sizeField() {
  const c = $("#field"), g = c.getContext("2d"), dpr = devicePixelRatio || 1;
  c.width = c.clientWidth * dpr; c.height = c.clientHeight * dpr;
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.font = '500 17px "Cascadia Mono", "Cascadia Code", Consolas, monospace';
  g.textBaseline = "top";
  const cw = Math.ceil(g.measureText("0".repeat(50)).width / 50);
  field.w = cw; field.dpr = dpr;
  field.cols = Math.ceil(c.clientWidth / cw); field.rows = Math.ceil(c.clientHeight / field.h);
  field.y0 = c.clientHeight - field.rows * field.h;
  const atlas = document.createElement("canvas");
  atlas.width = cw * 12 * dpr; atlas.height = field.h * dpr;
  const ag = atlas.getContext("2d");
  ag.setTransform(dpr, 0, 0, dpr, 0, 0);
  ag.font = g.font; ag.textBaseline = "top";
  for (let i = 0; i < RAMP.length; i++) {
    ag.fillStyle = RAMP[i][0];
    for (let s = 0; s < 2; s++) {
      const k = i * 2 + s;
      ag.save(); ag.beginPath(); ag.rect(k * cw, 0, cw, field.h); ag.clip();
      ag.fillText(RAMP[i][1][s], k * cw, 0);
      ag.restore();
    }
  }
  field.glyphs = atlas;
  field.seen = new Int8Array(field.cols * field.rows).fill(-1);
  field.wave = Array.from({ length: field.cols }, (_, x) => [Math.sin(x * 0.05), Math.cos(x * 0.05), Math.sin(x * 0.021), Math.cos(x * 0.021)]);
  g.clearRect(0, 0, c.clientWidth, c.clientHeight);
  drawField();
}
function drawField() {
  if (!field.seen) return;
  const c = $("#field"), g = c.getContext("2d"), { cols, rows, w, h, y0, dpr, glyphs, seen, wave } = field, t = performance.now() / 5000;
  const st = Math.sin(t), ct = Math.cos(t), cwPx = w * dpr, chPx = h * dpr;
  for (let y = 0; y < rows; y++) {
    const p2 = y * 0.09 - t * 0.7, s2 = Math.sin(p2), c2 = Math.cos(p2), py = y0 + y * h, baseY = (y / rows) * 0.75 - 0.3;
    for (let x = 0; x < cols; x++) {
      const wv = wave[x];
      const v = ((x / cols) * 0.5 + baseY + (wv[0] * ct + wv[1] * st) * 0.1 + (wv[2] * c2 + wv[3] * s2) * 0.13) * RAMP.length;
      const band = Math.min(RAMP.length - 1, Math.floor(v));
      const idx = band < 0 ? 0 : band * 2 + (v - band < 0.5 ? 1 : 2);
      const at = y * cols + x;
      if (seen[at] === idx) continue;
      seen[at] = idx;
      const px = x * w;
      g.clearRect(px, py, w, h);
      if (idx) g.drawImage(glyphs, (idx - 1) * cwPx, 0, cwPx, chPx, px, py, w, h);
    }
  }
}
const still = matchMedia("(prefers-reduced-motion: reduce)");
let fieldTick = 0, runTick = 9;
setInterval(() => {
  if (document.hidden) return;
  drawRunners(still.matches ? runTick : ++runTick);
  if (!$("#field").clientWidth) return;
  if (!still.matches && setting("movingBackground", true) !== false && (fieldTick++ & 1) === 0) drawField();
  if (chat) tickBuddies(buddyState, !still.matches);
}, 160);
document.addEventListener("pointerdown", () => { touchedAt = Date.now(); }, true);

let frame = 0;
function renderSoon() { if (!frame) frame = requestAnimationFrame(() => { frame = 0; renderMessages(); }); }

function renderAttachments() {
  const box = $("#attachments");
  box.hidden = !attachments.length;
  box.innerHTML = attachments.map((a, i) => a.name ? `<div class="thumb file">${FILE_ICON}<b>${esc(a.name)}</b><button class="rm" type="button" data-rm-img="${i}" aria-label="Remove ${esc(a.name)}">&times;</button></div>` : `<div class="thumb"><img src="${esc(imageUrl(a.id))}" data-preview-img="${esc(a.id)}" alt="Pasted image"><button class="rm" type="button" data-rm-img="${i}" aria-label="Remove image">&times;</button></div>`).join("");
}

function previewImage(id) {
  const el = $("#sheet");
  el.dataset.title = "Image";
  el.innerHTML = `<div class="sheet-top"><h2>Image</h2><button class="btn" type="button" data-close="1">Close</button></div><div class="lightbox"><img src="${esc(imageUrl(id))}" alt="Attached image"></div>`;
  el.onclick = (e) => { if (e.target.closest("[data-close]") || e.target.classList.contains("lightbox")) closeSheet(); };
  el.hidden = false;
}

async function prepareImageBlob(file) {
  const okType = ["image/png", "image/jpeg", "image/webp", "image/gif"].includes(file.type);
  if (file.type === "image/gif" && file.size <= 8 * 1024 * 1024) return file;
  if (okType && file.size <= 3 * 1024 * 1024) return file;
  return new Promise((resolve) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      URL.revokeObjectURL(url);
      const max = 1920;
      const scale = Math.min(1, max / Math.max(img.width || 1, img.height || 1));
      const w = Math.max(1, Math.round(img.width * scale));
      const h = Math.max(1, Math.round(img.height * scale));
      const c = document.createElement("canvas");
      c.width = w; c.height = h;
      c.getContext("2d").drawImage(img, 0, 0, w, h);
      c.toBlob((blob) => {
        if (blob && blob.size <= 4 * 1024 * 1024) return resolve(blob);
        c.toBlob((jpg) => resolve(jpg || blob || file), "image/jpeg", 0.9);
      }, "image/png");
    };
    img.onerror = () => { URL.revokeObjectURL(url); resolve(file); };
    img.src = url;
  });
}

async function uploadImageFile(file) {
  if (!online || !chat || locked()) return;
  if (attachments.length >= MAX_IMAGES) { notice(`You can attach up to ${MAX_IMAGES} things per message.`); return; }
  pasting = true;
  renderComposer();
  try {
    const blob = await prepareImageBlob(file);
    let res;
    try {
      res = await fetch(AICHAT.base + "/api/image", {
        method: "POST",
        headers: { "X-Token": AICHAT.token, "Content-Type": blob.type || "image/png" },
        body: blob,
      });
    } catch {
      setOnline(false);
      throw new Error("The helper isn't running.");
    }
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || "Could not attach image.");
    attachments.push({ id: data.id, mediaType: data.mediaType });
    touchedAt = Date.now();
    hideNotice();
    renderAttachments();
  } catch (e) {
    notice(e.message, true);
  }
  pasting = false;
  renderComposer();
}

async function pasteFromHelper(silentIfEmpty = false) {
  if (!online || !chat || locked() || pasting) return;
  if (attachments.length >= MAX_IMAGES) { notice(`You can attach up to ${MAX_IMAGES} things per message.`); return; }
  pasting = true;
  renderComposer();
  try {
    const r = await get("clipboard/image", {});
    if (r.empty) {
      if (!silentIfEmpty) notice("No image on your clipboard. Copy an image first (like Win+Shift+S or Copy Image).");
    } else if (r.id) {
      attachments.push({ id: r.id, mediaType: r.mediaType });
      touchedAt = Date.now();
      hideNotice();
      renderAttachments();
    }
  } catch (e) {
    if (!silentIfEmpty) notice(e.message, true);
  }
  pasting = false;
  renderComposer();
}

async function snapScreen() {
  if (!online || !chat || locked() || snapping || busy) return;
  if (attachments.length >= MAX_IMAGES) { notice(`You can attach up to ${MAX_IMAGES} things per message.`); return; }
  snapping = true;
  renderComposer();
  try {
    const r = await get("screen/snap", {});
    if (r.id) {
      attachments.push({ id: r.id, mediaType: r.mediaType });
      touchedAt = Date.now();
      hideNotice();
      renderAttachments();
    }
  } catch (e) {
    notice(e.message, true);
  }
  snapping = false;
  renderComposer();
}

// Opens the normal Windows file window on the main screen and waits for a choice there.
async function pickFiles() {
  if (!online || !chat || locked() || picking) return;
  if (attachments.length >= MAX_IMAGES) { notice(`You can attach up to ${MAX_IMAGES} things per message.`); return; }
  picking = true;
  renderComposer();
  notice("Choose files on your main screen.", false, true);
  try {
    const r = await get("files/pick", {}), room = MAX_IMAGES - attachments.length;
    attachments.push(...r.files.slice(0, room));
    if (r.files.length) touchedAt = Date.now();
    const problem = r.problem || (r.files.length > room ? `You can attach up to ${MAX_IMAGES} things per message.` : "");
    if (problem) notice(problem, true); else hideNotice();
    renderAttachments();
  } catch (e) {
    notice(e.message, true);
  }
  picking = false;
  renderComposer();
}

async function copyText(text, btn) {
  text = String(text || "");
  if (!text) return;
  let ok = false;
  try { await get("clipboard/text", { text }); ok = true; } catch {
    try { await navigator.clipboard.writeText(text); ok = true; } catch { /* clipboard unavailable */ }
  }
  if (!ok) { notice("Could not copy to clipboard.", true); return; }
  if (btn) {
    btn.textContent = "Copied";
    btn.classList.add("copied");
    clearTimeout(btn._t);
    btn._t = setTimeout(() => { btn.textContent = "Copy"; btn.classList.remove("copied"); }, 1600);
  }
}

function renderComposer() {
  const input = $("#input"), send = $("#sendBtn");
  input.style.height = "";
  if (input.scrollHeight > input.clientHeight + 2) input.style.height = Math.min(input.scrollHeight + 4, 150) + "px";
  send.classList.toggle("busy", busy);
  send.disabled = (!busy && !input.value.trim() && !attachments.length) || (!!chat && locked()) || (busy && !!chat?.live);
  const stop = busy && !chat?.live;
  input.disabled = $("#micBtn").disabled = !!chat && locked();
  $("#fileBtn").disabled = (!!chat && locked()) || picking;
  $("#fileBtn .word").textContent = picking ? "..." : "File";
  $("#snapBtn").disabled = (!!chat && locked()) || snapping || busy;
  $("#snapBtn .word").textContent = snapping ? "..." : "Snap";
  $("#pasteBtn").disabled = (!!chat && locked()) || pasting || busy;
  $("#pasteBtn .word").textContent = pasting ? "..." : "Paste";
  $(".word", send).textContent = stop ? "Stop" : "Send";
  $("use", send).setAttribute("href", stop ? "#i-stop" : "#i-send");
  $("#micBtn").classList.toggle("live", voicePhase === "listening");
  $("#micBtn .word").textContent = voicePhase === "listening" ? "Done" : "Talk";
}

function notice(text, bad, stay) {
  const n = $("#notice");
  clearTimeout(noticeTimer);
  n.hidden = false;
  n.className = bad ? "bad" : "";
  n.textContent = text;
  if (!stay) noticeTimer = setTimeout(hideNotice, 6000);
}
function hideNotice() { $("#notice").hidden = true; }

// The chat list, newest first, under headings that say how long ago. s.at is when the last message was written.
const workingSince = {}; // working chats stay in the order they started, so they don't swap places while they write
function byTime(list) {
  const now = Date.now(), midnight = new Date().setHours(0, 0, 0, 0), day = 86400000;
  for (const id of Object.keys(workingSince)) if (!list.some((s) => s.id === id && s.state === "working")) delete workingSince[id];
  for (const s of list) if (s.state === "working") workingSince[s.id] ||= s.at;
  const groups = [["Working now", (s) => s.state === "working"], ["Last hour", (s) => now - s.at < 3600000], ["Today", (s) => s.at >= midnight],
    ["Yesterday", (s) => s.at >= midnight - day], ["This week", (s) => s.at >= midnight - 6 * day], ["Older", () => true]].map(([name, fits]) => [name, fits, []]);
  for (const s of [...list].sort((a, b) => b.at - a.at)) groups.find((g) => g[1](s))[2].push(s);
  groups[0][2].sort((a, b) => workingSince[b.id] - workingSince[a.id]);
  return groups.filter((g) => g[2].length).map(([name, , chats]) => [name, chats]);
}
function clock(t, group) {
  const d = new Date(t), time = d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" }).toLowerCase().replace(" ", "");
  if (group === "Last hour") return ago(t) === "now" ? "Just now" : ago(t);
  if (group === "This week") return d.toLocaleDateString("en-US", { weekday: "short" }) + " " + time;
  if (group === "Older") return d.toLocaleDateString("en-US", { month: "short", day: "numeric", ...(d.getFullYear() !== new Date().getFullYear() && { year: "numeric" }) });
  return time;
}
let sessionsHTML = "";
async function refreshSessions() {
  if (!online) return;
  let list;
  try { const s = await get("sessions"); list = s.sessions; agyLinked = s.agyLinked; } catch { return; }
  const html = list.length ? byTime(list).map(([name, chats]) => `<div class="when"><h2>${name}</h2>${name === "Working now" ? `<span>${chats.length}</span>` : ""}</div>` + chats.map((s) => `<button class="session${chat?.origin === s.id ? " open" : ""}" type="button" data-${s.app === "claude" ? "session" : s.app}="${s.id}">
    <span class="top">${icon(s.app)}<span class="name">${esc(s.title || s.project)}</span></span>
    <span class="meta">${s.state === "working" ? "" : `<b>${clock(s.at, name)}</b>`}${s.project && s.project !== "No folder" && s.project !== s.title ? `<span class="cut">${esc(s.project)}</span>` : ""}</span>${s.state === "working" ? `<canvas class="run" data-run="${s.app}" data-at="${s.id.charCodeAt(0) % 7}" role="img" aria-label="Working"></canvas>` : ""}</button>`).join("")).join("")
    : `<p class="empty">No chats yet. When Claude or Antigravity replies on your PC, it shows up here.</p>`;
  if (html !== sessionsHTML) $("#sessionList").innerHTML = sessionsHTML = html;
}

// ---------- chat ----------
async function send(text, on = prefs.on, useAttachments = true) {
  text = text.trim();
  const savedAttachments = useAttachments ? attachments.slice() : [];
  const { kept, sent } = carried(savedAttachments);
  if ((!text && !savedAttachments.length) || busy || !chat) return;
  choiceDraft = {};
  if (chat.live) return sendLive(text, savedAttachments, useAttachments);
  const targets = on.filter((a) => prefs[a]).map((a) => ({ app: a, model: prefs[a], name: modelName(a) }));
  if (!targets.length) { notice("That model isn't available right now. Pick another one.", true); return; }
  busy = true;
  hideNotice();
  get("voice/hush", {}).catch(() => {});
  const mine = chat;
  mine.messages.push({ role: "user", text, ...kept });
  if (!mine.title) mine.title = text ? text.slice(0, 80) : kept.files?.[0].name || (kept.images.length === 1 ? "Image" : "Images");
  if (useAttachments) {
    $("#input").value = "";
    attachments = [];
    renderAttachments();
  }
  renderAll();
  const find = (id) => mine.messages.find((m) => m.id === id);
  let ended = 0;
  try {
    const res = await api("chat/send", { chat: mine.id, text, targets, ...sent });
    const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
    let buf = "";
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += value;
      const lines = buf.split("\n");
      buf = lines.pop();
      for (const line of lines) {
        const e = JSON.parse(line);
        if (e.type === "start") mine.messages.push({ ...e.message, live: true });
        if (e.type === "status") find(e.id).status = e.status;
        if (e.type === "text") find(e.id).text += e.delta;
        if (e.type === "end") {
          ended++;
          Object.assign(find(e.message.id), e.message, { live: false });
          if (!e.message.error) doneAt[e.message.app] = touchedAt = Date.now();
          if (prefs.speak && e.message.text && !e.message.error) get("voice/speak", { text: stripChoices(e.message.text), app: e.message.app }).catch(() => {});
        }
      }
      if (chat === mine) renderSoon();
    }
    if (ended < targets.length) throw new Error("The helper stopped before the answer was finished. Try again.");
  } catch (e) {
    mine.messages.forEach((m) => { m.live = false; });
    notice(e.message, true);
    if (!ended && useAttachments) {
      if (!$("#input").value) $("#input").value = text; // keep what was typed
      if (!attachments.length && savedAttachments.length) { attachments = savedAttachments; renderAttachments(); }
    }
  }
  busy = false;
  if (chat === mine) { renderMessages(); renderHead(); }
  renderComposer();
}

// Goes to the chat in the desktop app. The answer is read back from there.
async function sendLive(text, savedAttachments = [], useAttachments = true) {
  const { kept, sent } = carried(savedAttachments);
  const mine = chat, item = { role: "user", text, ...kept, at: Date.now(), note: "Sending" };
  busy = true;
  hideNotice();
  get("voice/hush", {}).catch(() => {});
  pending.push(item);
  if (useAttachments) {
    $("#input").value = "";
    attachments = [];
    renderAttachments();
  }
  renderAll();
  try {
    await get("live/send", { chat: mine.id, text, ...sent });
    item.note = `Sent. Waiting for ${APPS[mine.live.app]} to read it`;
  } catch (e) {
    pending = pending.filter((p) => p !== item);
    if (chat === mine) {
      notice(e.message, true);
      if (useAttachments) {
        if (!$("#input").value) $("#input").value = text;
        if (!attachments.length && savedAttachments.length) { attachments = savedAttachments; renderAttachments(); }
      }
    }
  }
  busy = false;
  if (chat === mine) { renderMessages(true); renderComposer(); followLive(); }
}

let liveTimer = 0;
async function followLive() {
  clearTimeout(liveTimer);
  const mine = chat;
  if (!mine?.live) return;
  try {
    const v = await get("live/view", { chat: mine.id });
    if (chat !== mine) return;
    const was = mine.live, before = JSON.stringify([was, mine.messages.at(-1), pending.length]);
    mine.live = { app: v.app, connected: v.connected, working: v.working, needsYou: v.needsYou, plan: v.plan, saved: v.saved };
    mine.title = v.title; mine.messages = v.messages;
    pending = pending.filter((p) => !v.messages.some((m) => {
      if (m.role !== "user" || m.at <= p.at - 5000) return false;
      const ids = [...(p.images || []), ...(p.files || []).map((f) => f.id)];
      if (ids.length) return ids.every((id) => String(m.text || "").includes(id) || m.images?.includes(id));
      return m.text === p.text;
    }));
    if (JSON.stringify([mine.live, mine.messages.at(-1), pending.length]) !== before) { renderHead(); renderMessages(); renderComposer(); }
    const last = mine.messages.at(-1);
    if (was.working !== v.working) refreshSessions();
    if (was.working && !v.working) doneAt[v.app] = touchedAt = Date.now();
    if (prefs.speak && was.working && !v.working && last?.role === "assistant" && last.text) get("voice/speak", { text: last.text, app: last.app }).catch(() => {});
  } catch { /* the helper reconnects by itself */ }
  if (chat === mine) liveTimer = setTimeout(followLive, 2000);
}

async function openChat(options) {
  if (busy) { notice("Still answering. Stop it first, or wait for the reply.", true); return; }
  try {
    chat = (await get("chat/new", options)).chat;
    if (chat.live) chat.messages = chat.live.messages;
    pending = [];
    attachments = [];
    choiceDraft = {};
    renderAttachments();
    closeSheet();
    $("#app").dataset.view = "chat";
    if (chat.copy) { prefs.on = [chat.copy]; store(); }
    if (chat.copy && !options.copy) notice("This session is closed in Claude desktop, so this is a copy and your messages won't show there. To reply for real, open it on your PC first.", false, true);
    else if (chat.live?.app === "agy" && !chat.live.connected) notice("To reply here, open Antigravity on your PC and turn on AI Chat Link under Automations.", false, true);
    else hideNotice();
    renderAll();
    followLive();
    refreshSessions();
  } catch (e) { notice(e.message, true); }
}

// In a live chat this happens in a copy, so the desktop app's chat isn't disturbed.
async function askOther(app) {
  if (chat.live) { await openChat(copyOf()); if (chat.live) return; }
  send("What do you think of that last reply? Add anything it missed and say where you disagree.", [app], false);
}

// ---------- pickers ----------
// groups: [{ title, options: [{ name, note, on, pick }] }]
function sheet(title, groups) {
  const el = $("#sheet"), all = groups.flatMap((g) => g.options), keep = !el.hidden && el.dataset.title === title ? $(".scroll", el).scrollTop : 0;
  let i = 0;
  el.dataset.title = title;
  el.innerHTML = `<div class="sheet-top"><h2>${title}</h2><button class="btn" type="button" data-close="1">Close</button></div><div class="scroll">${groups.map((g) => `${g.title ? `<h3>${icon(g.app)}${g.title}</h3>` : ""}<div class="grid">${g.options.map((o) => `<button class="opt${o.on ? " on" : ""}" type="button" data-i="${i++}">${esc(o.name)}${o.note ? `<small>${esc(o.note)}</small>` : ""}</button>`).join("") || `<p class="empty">Nothing to choose from. Check that ${g.title || "this app"} is installed and signed in.</p>`}</div>`).join("")}</div>`;
  el.hidden = false;
  $(".scroll", el).scrollTop = keep;
  el.onclick = (e) => {
    if (e.target.closest("[data-close]")) return closeSheet();
    const b = e.target.closest("[data-i]");
    if (b) all[b.dataset.i].pick();
  };
}
function closeSheet() { $("#sheet").hidden = true; }

function pickModel() {
  const both = prefs.on.length > 1;
  sheet(both ? "Choose models" : "Choose a model", prefs.on.map((app) => ({ app, title: both ? APPS[app] : "", options: models[app].map((m) => ({
    name: m.name, on: m.id === prefs[app],
    pick() { prefs[app] = m.id; store(); renderHead(); if (both) pickModel(); else closeSheet(); },
  })) })));
}
function pickProject() {
  sheet("What is this chat about?", [{ options: [{ name: "Anything", note: "No project", on: !inProject(), pick: () => openChat({ cwd: null }) },
    ...(agyLinked ? [{ name: "In the Antigravity app", note: "Starts a live chat there", on: chat.live?.app === "agy" && !chat.origin, pick: () => openChat({ agyNew: true }) }] : []),
    ...projects.map((p) => ({ name: p.project, note: p.cwd, on: p.cwd === chat.cwd, pick: () => openChat({ cwd: p.cwd }) }))] }]);
}
function openMenu() {
  const wide = innerWidth >= 1300;
  sheet("Menu", [{ options: [
    ...(wide ? [] : [{ name: "New chat", note: inProject() ? "About " + chat.project : "Start fresh", pick: newHere },
      { name: "Your chats", note: "From Claude and Antigravity", pick: showReplies }]),
    ...(chat.live ? [{ name: "Continue in a copy", note: "Leaves the real chat alone", pick: () => openChat(copyOf()) }] : [{ name: "Change model", note: modelLine(), pick: pickModel }]),
    { name: "Change project", note: inProject() ? chat.project : "No project", pick: pickProject },
    { name: "Usage", note: "Your plan limits", pick: showUsage },
    { name: "Read aloud", note: prefs.speak ? "On. Tap to turn off" : "Off. Tap to turn on", on: prefs.speak, pick() { toggleSpeak(); openMenu(); } },
  ] }]);
}
// ---------- usage ----------
let usageTimer = 0;
function usageHTML(app, u) {
  let group = "";
  const rows = !u ? `<p class="empty wait">Checking</p>` : u.error ? `<p class="empty">${esc(u.error)}</p>` : u.limits.map((l) => {
    const head = l.group && l.group !== group ? `<h4>${esc(group = l.group)}</h4>` : "";
    return `${head}<div class="limit${l.used >= 90 ? " high" : ""}"><span class="cut">${esc(l.name)}</span><b>${l.used >= 100 ? "Used up" : l.used + "% used"}</b>
      <span class="meter"><i style="width:${Math.min(100, l.used)}%"></i></span>${l.resets ? `<small>Resets ${esc(l.resets)}</small>` : ""}</div>`;
  }).join("");
  return `<div><h3>${icon(app)}${APPS[app]}</h3>${rows}</div>`;
}
// Checked when opened, then once a minute for as long as it stays open.
async function showUsage() {
  const el = $("#sheet"), open = () => !el.hidden && el.dataset.title === "Usage";
  clearTimeout(usageTimer);
  if (!open()) {
    el.dataset.title = "Usage";
    el.innerHTML = `<div class="sheet-top"><h2>Usage</h2><button class="btn" type="button" data-close="1">Close</button></div><div class="scroll"><div class="usage">${usageHTML("claude")}${usageHTML("agy")}</div></div>`;
    el.onclick = (e) => { if (e.target.closest("[data-close]")) closeSheet(); };
    el.hidden = false;
  }
  let u;
  try { u = await get("usage"); } catch (e) { u = { claude: { error: e.message }, agy: { error: e.message } }; }
  if (!open()) return;
  $(".usage", el).innerHTML = usageHTML("claude", u.claude) + usageHTML("agy", u.agy);
  clearTimeout(usageTimer);
  usageTimer = setTimeout(() => { if (open()) showUsage(); }, 60000);
}

const newHere = () => openChat({ cwd: (inProject() && chat.cwd) || null });
const copyOf = () => ({ copy: true, [{ agy: "agyId", desk: "deskId" }[chat.live.app] || "sessionId"]: chat.origin });
function showReplies() { closeSheet(); $("#app").dataset.view = "sessions"; refreshSessions(); }
// The chat list beside the chat, on wide sizes. The choice is remembered.
function showSide(on) {
  prefs.side = on; store();
  $("#app").classList.toggle("solo", !on);
  if (chat) $("#messages").scrollTop = 1e9;
}
function toggleSpeak() {
  prefs.speak = !prefs.speak; store(); renderHead();
  if (!prefs.speak) get("voice/hush", {}).catch(() => {});
}

// ---------- voice ----------
async function mic() {
  if (voicePhase === "listening") { get("voice/finish", {}).catch(() => {}); return; }
  if (voicePhase !== "idle") return;
  try {
    const s = await get("voice/listen", {});
    if (s.error) throw new Error(s.error);
    voicePhase = "starting";
    prefs.speak = true; store(); renderHead(); // talking to it means you want to hear it
    showVoice(s);
    clearTimeout(voiceTimer);
    voiceTimer = setTimeout(pollVoice, 120);
  } catch (e) { voicePhase = "idle"; notice(e.message, true); }
  renderComposer();
}
let levels = Array(16).fill(0);
function showVoice(s) {
  const n = $("#notice");
  clearTimeout(noticeTimer);
  n.hidden = false; n.className = "";
  if (s.phase === "listening") {
    if (!$("#meter")) n.innerHTML = `<span id="meter"></span><span>Listening. Pause when you're done.</span><button class="btn" type="button" id="micCancel">Cancel</button>`;
    levels = levels.slice(-15).concat(s.level);
    $("#meter").textContent = levels.map((v) => "\u2581\u2582\u2583\u2584\u2585\u2586\u2587\u2588"[Math.min(7, Math.floor(v * 8))]).join("");
  } else n.textContent = s.phase === "transcribing" ? "Writing down what you said" : "Turning on the microphone";
}
async function pollVoice() {
  let s;
  try { s = await get("voice/poll"); } catch { voicePhase = "idle"; renderComposer(); return; }
  voicePhase = s.phase;
  if (s.phase !== "idle") { showVoice(s); renderComposer(); voiceTimer = setTimeout(pollVoice, 120); return; }
  hideNotice();
  if (s.error) notice(s.error, true);
  if (s.text) {
    const input = $("#input");
    input.value = (input.value.trim() + " " + s.text).trim();
    if (setting("voiceAutoSend", true) !== false && !busy) send(input.value);
  }
  renderComposer();
}

// ---------- events ----------
$("#composer").addEventListener("submit", (e) => {
  e.preventDefault();
  if (busy) get("chat/stop", { chat: chat.id }).catch((x) => notice(x.message, true));
  else send($("#input").value);
});
$("#input").addEventListener("input", renderComposer);
$("#input").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); if (!busy) send(e.target.value); }
});
document.addEventListener("paste", async (e) => {
  if (!chat || locked() || busy || !$("#sheet").hidden || $("#app").dataset.view === "sessions") return;
  const cd = e.clipboardData;
  const files = [];
  if (cd?.items) {
    for (const item of cd.items) {
      if (item.kind === "file" && item.type.startsWith("image/")) {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
  }
  if (!files.length && cd?.files) {
    for (const f of cd.files) if (f.type.startsWith("image/")) files.push(f);
  }
  if (files.length) {
    e.preventDefault();
    for (const f of files) {
      if (attachments.length >= MAX_IMAGES) { notice(`You can attach up to ${MAX_IMAGES} things per message.`); break; }
      await uploadImageFile(f);
    }
    return;
  }
  // In iCUE's embedded webview, clipboard bitmaps may not appear in clipboardData.
  // If there is no text in the paste either, ask the local helper to read the OS clipboard.
  if (!cd?.getData("text/plain")) await pasteFromHelper(true);
});
document.addEventListener("click", (e) => {
  const at = (s) => e.target.closest(s);
  let b;
  if (at("#fileBtn")) pickFiles();
  else if (at("#snapBtn")) snapScreen();
  else if (at("#pasteBtn")) pasteFromHelper(false);
  else if ((b = at("[data-rm-img]"))) { attachments.splice(+b.dataset.rmImg, 1); renderAttachments(); renderComposer(); }
  else if ((b = at("[data-preview-img]"))) previewImage(b.dataset.previewImg);
  else if ((b = at("[data-copy-code]"))) copyText(b.nextElementSibling?.textContent || "", b);
  else if ((b = at("[data-copy-msg]"))) { const m = chat?.messages.find((x) => x.id === b.dataset.copyMsg); if (m) copyText(stripChoices(m.text), b); }
  else if ((b = at("[data-pick]"))) send(b.dataset.pick, prefs.on, false);
  else if ((b = at("[data-q-toggle]"))) {
    const id = b.dataset.qToggle, qi = +b.dataset.qi, label = b.dataset.label;
    const m = chat?.messages.find((x) => x.id === id);
    const q = m?.questions?.[qi];
    if (!q) return;
    choiceDraft[id] = choiceDraft[id] || {};
    const set = choiceDraft[id][qi] || (choiceDraft[id][qi] = new Set());
    if (q.multi) { if (set.has(label)) set.delete(label); else set.add(label); }
    else { const had = set.has(label); set.clear(); if (!had) set.add(label); }
    renderMessages();
  } else if ((b = at("[data-q-send]"))) {
    const id = b.dataset.qSend, m = chat?.messages.find((x) => x.id === id), draft = choiceDraft[id];
    if (!m?.questions || !draft) return;
    const lines = m.questions.map((q, qi) => {
      const vals = [...(draft[qi] || [])];
      if (!vals.length) return null;
      const head = q.header || q.question || `Question ${qi + 1}`;
      return m.questions.length > 1 ? `${head}: ${vals.join(", ")}` : vals.join(", ");
    }).filter(Boolean);
    if (lines.length) send(lines.join("\n"), prefs.on, false);
  }
  else if (at("#micBtn")) mic();
  else if (at("#micCancel")) { get("voice/cancel", {}).catch(() => {}); clearTimeout(voiceTimer); voicePhase = "idle"; hideNotice(); renderComposer(); }
  else if (at("#hideSide")) showSide(false);
  else if (at("#showSide")) showSide(true);
  else if (at("#toChat")) $("#app").dataset.view = "chat";
  else if (at("#latestBtn")) $("#messages").scrollTop = 1e9;
  else if ((b = at("[data-session]"))) openChat({ sessionId: b.dataset.session });
  else if ((b = at("[data-agy]"))) openChat({ agyId: b.dataset.agy });
  else if ((b = at("[data-desk]"))) openChat({ deskId: b.dataset.desk });
  else if (at("[data-do=desk-open]")) get("desk/open", { chat: chat.id }).then(() => notice("Opening it in Claude. New messages show up here once the app has saved them.")).catch((x) => notice(x.message, true));
  else if (at("[data-do=desk-copy]")) openChat(copyOf());
  else if (!chat) return;
  else if (at("#speakBtn")) toggleSpeak();
  else if (at("#newBtn")) newHere();
  else if (at("#usageBtn")) { if ($("#sheet").hidden || $("#sheet").dataset.title !== "Usage") showUsage(); else closeSheet(); }
  else if (at("#modelBtn")) pickModel();
  else if (at("#menuBtn")) { if ($("#sheet").hidden) openMenu(); else closeSheet(); }
  else if (at("#projectBtn") || at("[data-do=project]")) pickProject();
  else if (at("[data-do=replies]")) showReplies();
  else if ((b = at("[data-idea]"))) send(b.dataset.idea);
  else if ((b = at("[data-who]"))) {
    prefs.on = b.dataset.who === "both" ? ["claude", "agy"] : [b.dataset.who];
    store(); renderHead();
    if (!$("#sheet").hidden) closeSheet();
  } else if ((b = at("[data-ask]"))) askOther(b.dataset.ask);
  else if ((b = at("[data-say]"))) { const m = chat.messages.find((x) => x.id === b.dataset.say); get("voice/hush", {}).then(() => get("voice/speak", { text: stripChoices(m.text), app: m.app })).catch((x) => notice(x.message, true)); }
});

// If iCUE delivers touch as a mouse, let a drag scroll the lists.
let drag = null;
document.addEventListener("pointerdown", (e) => {
  const el = e.pointerType === "mouse" && e.target.closest(".scroll");
  drag = el ? { el, y: e.clientY, top: el.scrollTop, moved: false } : null;
});
document.addEventListener("pointermove", (e) => {
  if (!drag || !e.buttons) return;
  if (Math.abs(e.clientY - drag.y) > 10) drag.moved = true;
  if (drag.moved) { drag.el.scrollTop = drag.top - (e.clientY - drag.y); getSelection().removeAllRanges(); }
});
document.addEventListener("click", (e) => { if (drag?.moved) { e.stopPropagation(); e.preventDefault(); } drag = null; }, true);

window.addEventListener("resize", () => { applySettings(); $("#messages").scrollTop = 1e9; });

$("#messages").addEventListener("scroll", showLatest, { passive: true });
new ResizeObserver(() => { sizeField(); placeBuddies(); }).observe($("#stage"));

document.title = "AI Chat";
showSide(prefs.side);
renderComposer();
applySettings();
connect();
setInterval(() => { if (!document.hidden) refreshSessions(); }, 5000);
