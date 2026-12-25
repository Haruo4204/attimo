"use strict";
const { invoke, convertFileSrc } = window.__TAURI__.core;
const win = window.__TAURI__.window.getCurrentWindow();
const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...children) => {
  const { data = {}, ...rest } = props;
  const e = Object.assign(document.createElement(tag), rest);
  for (const k in data) e.setAttribute(k, data[k]);
  e.append(...children);
  return e;
};
const text = (node, value) => { if (node.textContent !== value) node.textContent = value; };
const press = (node, on) => node.setAttribute("aria-pressed", String(!!on));

let settings, now = null, clips = [], games = [];
const LENGTHS = [["15 s", 15], ["30 s", 30], ["60 s", 60], ["2 min", 120]], THEMES = [["Sakura asphalt", "sakura-asphalt", "#f0b3bd"], ["Wisteria concrete", "wisteria-concrete", "#c8b9de"], ["Apricot tarmac", "apricot-tarmac", "#ebc3a5"], ["Matcha curb", "matcha-curb", "#c1d1af"],
  ["Hydrangea rain", "hydrangea-rain", "#b4c8df"], ["Rosewood smoke", "rosewood-smoke", "#de9faa"], ["Old lace", "old-lace", "#e8dcb9"], ["Mono ash", "mono-ash", "#e4e4e4"]];
const inWords = (n) => n === 120 ? "2 minutes" : n === 1 ? "1 second" : `${n} seconds`;
const short = (n) => { n = Math.round(n); return n < 120 ? `${n} s` : n % 60 ? `${Math.floor(n / 60)} min ${n % 60} s` : `${n / 60} min`; };
const clock = (n) => `${Math.floor(n / 60)}:${String(Math.floor(n % 60)).padStart(2, "0")}`;
const size = (mb) => mb >= 1000 ? (mb / 1000).toFixed(1) + " GB" : Math.round(mb) + " MB";
const keys = (joint) => settings.hotkey.split("+").join(joint);

// The line at the bottom: undo, and anything that went wrong.
let toastTimer;
function toast(message, button, run) {
  clearTimeout(toastTimer);
  text($("toastText"), String(message));
  $("toastButton").textContent = button ?? "Close";
  $("toastButton").onclick = () => { $("toast").hidden = true; run?.(); };
  $("toast").hidden = false;
  toastTimer = setTimeout(() => ($("toast").hidden = true), 12000);
}
const tell = (e) => toast(e);

// Title bar and pages. Going back slides the other way.
$("winMin").onclick = () => win.minimize();
$("winClose").onclick = () => win.close();
let depth = 0;
function route() {
  const [page, which] = location.hash.slice(1).split("/");
  let name = ["clips", "clip", "settings"].includes(page) ? page : "home";
  if (name === "clip") { open(clips.find((c) => c.id === Number(which))); if (!selected) name = "clips"; }
  const inside = name === "settings" && pages.find((p) => p.name === which);
  const at = name === "home" ? 0 : name === "clip" || inside ? 2 : 1;
  document.body.toggleAttribute("data-back", at < depth);
  depth = at;
  for (const m of document.querySelectorAll("main")) { m.hidden = true; void m.offsetWidth; m.hidden = m.id !== name; }
  text($("where"), { home: "attimo", clips: "Clips", clip: "Clip", settings: inside ? which : "Settings" }[name]);
  $("back").hidden = !at;
  $("logo").hidden = !!at;
  $("gear").hidden = name === "settings";
  $("back").href = name === "clip" ? "#clips" : inside ? "#settings" : "#home";
  if (name !== "clip") video.pause();
  if (name === "clips") drawClips();
  if (name === "settings") { show(inside?.name); loadGames(); devices(); }
}
addEventListener("hashchange", route);
addEventListener("keydown", (e) => { if (e.key === "Escape" && depth && !catching && !title.isContentEditable) location.hash = $("back").hash; });

// Settings. Every control saves itself; a refused change is shown and put back.
let saving = Promise.resolve();
function change(edit) {
  return (saving = saving.then(async () => {
    const next = structuredClone(settings);
    edit(next);
    try { settings = await invoke("set_settings", { new: next }); } catch (e) { tell(e); }
    sync();
    refresh();
  }));
}
const syncs = [];
function sync() {
  document.body.dataset.theme = settings.theme;
  for (const s of syncs) s();
  drawStatus();
}
function choice(label, options, read, write) {
  const buttons = options.map(([name, value]) => {
    const b = el("button", { className: "o", textContent: name, onclick: () => change((s) => write(s, value)) });
    syncs.push(() => press(b, read(settings) === value));
    return b;
  });
  return el("div", { className: "choice", data: { role: "group", "aria-label": label } }, ...buttons);
}
function onOff(label, read, write) {
  const b = el("button", { className: "switch", onclick: () => change((s) => write(s, !read(s))), data: { role: "switch", "aria-label": label } });
  syncs.push(() => b.setAttribute("aria-checked", String(read(settings))));
  return b;
}
function slider(label, read, write) {
  const input = el("input", { type: "range", min: 0, max: 150, data: { "aria-label": label } }), out = el("span");
  input.oninput = () => text(out, input.value + "%");
  input.onchange = () => change((s) => write(s, input.value / 100));
  syncs.push(() => { input.value = Math.round(read(settings) * 100); text(out, Math.round(read(settings) * 100) + "%"); });
  return el("div", { className: "slide" }, input, out);
}
function select(label, read, write) {
  const e = el("select", { data: { "aria-label": label } });
  e.onchange = () => change((s) => write(s, e.value));
  syncs.push(() => (e.value = read(settings)));
  return e;
}
// One line of a settings page. `about` is a text, or a function of the settings.
function row(name, about, ...controls) {
  const line = el("div");
  if (typeof about === "function") syncs.push(() => text(line, about(settings)));
  else line.textContent = about;
  const r = el("div", { className: "row" }, el("div", {}, el("strong", { textContent: name }), line), ...controls);
  r.about = line;
  return r;
}
const button = (name, run, cls = "key") => el("button", { className: cls, textContent: name, onclick: run });

for (let i = 0; i < 20; i++) { const b = el("i"); b.style.setProperty("--i", i); $("blocks").append(b); }
for (let i = 0; i < 40; i++) $("track").append(el("i"));
$("lengths").append(choice("How much to keep", LENGTHS, (s) => s.replay_seconds, (s, v) => (s.replay_seconds = v)));

let catching = false;
const shortcut = button("", () => { catching = true; text(shortcut, "Press keys…"); }, "key");
const endCatch = () => { catching = false; text(shortcut, keys(" + ")); };
shortcut.onblur = () => catching && endCatch();
shortcut.onkeydown = (e) => {
  if (!catching || e.key === "Tab") return;
  e.preventDefault();
  if (e.key === "Escape") return endCatch();
  const key = /^Key[A-Z]$|^Digit\d$/.test(e.code) ? e.code.slice(-1) : /^F\d+$/.test(e.code) ? e.code : null;
  if (!key) return;
  catching = false;
  change((s) => (s.hotkey = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", key].filter(Boolean).join("+")));
};
syncs.push(endCatch);
const clipSize = el("strong");
syncs.push(() => text(clipSize, size(settings.replay_seconds * settings.bitrate_mbps / 8)));

const mic = select("Microphone", (s) => s.mic.device, (s, v) => { s.mic.device = v; s.mic.enabled = s.sound_enabled = true; });
const micRow = row("Microphone", "", mic);
const voiceVolume = row("Voice volume", "", slider("Voice volume", (s) => s.mic.volume, (s, v) => (s.mic.volume = v)));
const gameVolume = row("Game", "What the game plays.", slider("Game volume", (s) => s.sound_volume, (s, v) => (s.sound_volume = v)));
const noise = row("Noise cancellation", "", choice("Noise cancellation", [["Off", ""], ["Low", "low"], ["Medium", "medium"], ["High", "high"]],
  (s) => s.mic.noise_cancellation ? s.mic.strength : "",
  (s, v) => { s.mic.noise_cancellation = !!v; if (v) s.mic.strength = v; }));

const clipThat = row("Say “clip that”", "", onOff("Say clip that", (s) => s.clip_that, (s, v) => (s.clip_that = v)));

const gamePage = el("div");
const encoder = select("Video encoder", (s) => s.encoder, (s, v) => (s.encoder = v));
encoder.append(...[["auto", "Automatic"], ["nvenc", "NVIDIA"], ["amf", "AMD"], ["qsv", "Intel"], ["software", "Processor (slower)"]].map(([value, name]) => el("option", { value, textContent: name })));
const limit = el("input", { type: "number", min: 0, max: 100000, data: { "aria-label": "Storage limit in GB" } });
limit.onchange = () => change((s) => (s.max_storage_gb = Math.max(0, Math.round(Number(limit.value) || 0))));
syncs.push(() => (limit.value = settings.max_storage_gb));

// Tests. A result appears only when the test has run.
const testButtons = [];
const result = () => el("div", { className: "more", data: { role: "status" } });
const meter = el("div", { className: "meter", hidden: true, data: { "aria-hidden": "true" } }, el("div"));
const verdict = (out, message, ok) => { out.className = ok === false ? "more bad" : "more"; out.replaceChildren(message); };
async function test(out, run) {
  testButtons.forEach((b) => (b.disabled = true));
  try { await run(); } catch (e) { verdict(out, String(e), false); } finally { testButtons.forEach((b) => (b.disabled = false)); }
}
async function metered(run) {
  meter.hidden = false;
  let going = true;
  (async () => { while (going) { meter.firstChild.style.transform = `scaleX(${Math.min(1, await invoke("level"))})`; await new Promise((r) => setTimeout(r, 60)); } })();
  try { return await run(); } finally { going = false; meter.hidden = true; }
}
const testButton = (name, run) => { const b = button(name, run); testButtons.push(b); return b; };
const player = new Audio();
async function hear(cleaned) {
  URL.revokeObjectURL(player.src);
  player.src = URL.createObjectURL(new Blob([await invoke("sample", { cleaned })], { type: "audio/wav" }));
  await player.play();
}
const micOut = result(), soundOut = result(), recordOut = result();
let watching = false;
const watch = testButton("Live level", async () => {
  if (watching) return invoke("stop_test");
  watching = true;
  micOut.replaceChildren();
  const done = test(micOut, () => metered(() => invoke("watch_mic")));
  watch.disabled = false;
  text(watch, "Stop");
  await done;
  watching = false;
  text(watch, "Live level");
});
const micTest = testButton("Record 5 seconds", () => test(micOut, async () => {
  verdict(micOut, "Recording. Speak now…");
  const v = await metered(() => invoke("test_mic", { seconds: 5 }));
  verdict(micOut, v.message, v.ok);
  micOut.append(el("div", { className: "act" }, button("Play original", () => hear(false).catch(tell)), button("Play cleaned", () => hear(true).catch(tell))));
}));
const soundTest = testButton("Play a tone", () => test(soundOut, async () => {
  verdict(soundOut, "Playing and listening…");
  const v = await invoke("test_sound");
  verdict(soundOut, v.message, v.ok);
}));
function report(r) {
  recordOut.className = "more";
  recordOut.replaceChildren(el("b", { textContent: r.passed ? "Passed" : "Failed", className: r.passed ? "" : "bad" }),
    el("ul", {}, ...r.checks.map((c) => el("li", { className: c.passed === false ? "bad" : "", textContent: `${c.passed === null ? "Not judged" : c.passed ? "OK" : "Failed"}: ${c.name} (${c.detail})` }))));
}
const recordTest = testButton("Record a test clip", () => test(recordOut, async () => {
  verdict(recordOut, settings.mic.enabled ? "Recording a short clip. Say something…" : "Recording a short clip…");
  report(await invoke("test_recording"));
}));
const lastTest = testButton("Check the latest clip", () => test(recordOut, async () => {
  if (!clips.length) return verdict(recordOut, "There is no clip to check yet.");
  verdict(recordOut, "Checking…");
  report(await invoke("check_clip", { id: clips[0].id }));
}));
const numbers = el("div", { className: "more numbers" });
const costRow = row("In use now", "With this window open.", numbers);

const swatches = el("div", { className: "swatches", data: { role: "group", "aria-label": "Colours" } }, ...THEMES.map(([name, id, colour], i) => {
  const b = el("button", { className: "swatch", title: name, onclick: () => change((s) => (s.theme = id)), data: { "aria-label": name } });
  b.style.background = colour;
  syncs.push(() => press(b, (THEMES.find((t) => t[1] === settings.theme) ?? THEMES[0])[1] === id));
  return b;
}));

const PAGES = {
  Recording: [
    row("Shortcut", "Works inside any game.", shortcut),
    row("Quality", (s) => `${s.bitrate_mbps} Mbps at the game's own size.`, choice("Quality", [["Light", 25], ["Balanced", 50], ["Fine", 80]], (s) => s.bitrate_mbps, (s, v) => (s.bitrate_mbps = v))),
    row("Frames per second", "", choice("Frames per second", [["30", 30], ["60", 60], ["120", 120]], (s) => s.fps, (s, v) => (s.fps = v))),
    row("Folder", (s) => s.clips_dir, button("Change", async () => {
      const dir = await invoke("pick_folder");
      if (dir) change((s) => (s.clips_dir = dir));
    })),
    row("Storage limit", (s) => s.max_storage_gb ? "Above it the oldest clips are deleted for good. Clips with a star stay." : "0 keeps every clip.", el("div", { className: "unit" }, limit, "GB")),
    row("Size of one clip", "Also the memory used while you play.", clipSize),
  ],
  Sound: [
    gameVolume,
    row("Discord", (s) => s.sound === "system" ? "Already part of Other apps." : "Your friends in voice chat.", onOff("Discord", (s) => s.discord, (s, v) => (s.discord = v))),
    row("Other apps", "Music, browser and everything else.", onOff("Other apps", (s) => s.sound === "system", (s, v) => (s.sound = v ? "system" : "game"))),
    row("Your voice", "Also on a track of its own.", onOff("Your voice", (s) => s.mic.enabled, (s, v) => { s.mic.enabled = v; if (v) s.sound_enabled = true; })),
    micRow, voiceVolume, noise, clipThat,
  ],
  Games: [gamePage],
  App: [
    row("Colours", (s) => (THEMES.find((t) => t[1] === s.theme) ?? THEMES[0])[0], swatches),
    row("Hold games", "Off stops all recording.", onOff("Hold games", (s) => s.enabled, (s, v) => (s.enabled = v))),
    row("Start with Windows", "Waits next to the clock.", onOff("Start with Windows", (s) => s.start_with_windows, (s, v) => (s.start_with_windows = v))),
    row("Sound when kept", "", onOff("Sound when kept", (s) => s.save_sound, (s, v) => (s.save_sound = v))),
    row("Notice in game", "", onOff("Notice in game", (s) => s.notice, (s, v) => (s.notice = v))),
    row("Check for updates", "Asks GitHub at the start and once a day.", onOff("Check for updates", (s) => s.check_updates, (s, v) => (s.check_updates = v))),
  ],
  Tests: [
    row("Microphone", "Hear yourself with and without noise cancellation.", el("div", { className: "act" }, watch, micTest), meter, micOut),
    row("Computer sound", "Plays a short tone and listens for it.", soundTest, soundOut),
    row("Recording", "Without a game, a small test window opens and beeps.", el("div", { className: "act" }, lastTest, recordTest), recordOut),
    row("Video encoder", "Automatic uses the graphics card.", encoder),
    costRow,
  ],
};
const pages = Object.entries(PAGES).map(([name, rows], i) => {
  const page = el("div", { hidden: true }, ...rows), arrow = el("span");
  draw(arrow, "next");
  const tab = el("a", { className: "tab", href: "#settings/" + name }, name, arrow);
  tab.style.setProperty("--i", i);
  $("pages").append(page);
  $("tabs").append(tab);
  return { name, page };
});
function show(name) {
  $("tabs").hidden = !!name;
  for (const p of pages) p.page.hidden = p.name !== name;
  $("settings").scrollTop = 0;
}

// Pictures of clips, made by the app when one first comes into view.
const pictures = new Map();
const seen = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (!isIntersecting) continue;
    seen.unobserve(target);
    const id = target.clip;
    if (!pictures.has(id)) pictures.set(id, invoke("picture", { id }).then(convertFileSrc));
    pictures.get(id).then((src) => target.append(el("img", { src, alt: "" })), () => pictures.delete(id));
  }
});
function image(clip, tag = "span") {
  const box = el(tag, { className: "im" });
  if (clip) { box.clip = clip.id; seen.observe(box); }
  return box;
}

// Status: the home page, the corner of the clips page and the measurements.
let lastSave = null, kept = false, keptTimer, busy = false;
async function refresh() {
  if (document.hidden) return;
  now = await invoke("overview");
  const save = now.last_save;
  if (save && lastSave !== null && save.number !== lastSave) {
    if (save.ok) {
      kept = true;
      clearTimeout(keptTimer);
      keptTimer = setTimeout(() => { kept = false; drawStatus(); }, 3200);
      loadClips();
    } else tell(save.message);
  }
  lastSave = save?.number ?? 0;
  drawStatus();
}
function drawStatus() {
  if (!now) return;
  const length = settings.replay_seconds, held = Math.min(length, Math.round(now.buffer_ms / 1000)), idle = !now.recording;
  const problem = now.problems.join(" "), big = $("big"), blocks = $("blocks"), lit = idle ? 0 : Math.round((held / length) * 20);
  const word = kept ? "Kept" : !settings.enabled ? "Paused" : idle ? "Waiting" : String(held);
  if (word === "Kept" && big.textContent !== word) { big.classList.remove("pop"); void big.offsetWidth; big.classList.add("pop"); }
  text(big, word);
  big.classList.toggle("n", !idle && !kept);
  $("sub").className = problem ? "bad" : "";
  text($("sub"), problem || (!settings.enabled ? "Turn Hold games on in Settings, App." : idle ? now.ignored.length ? `${now.ignored.join(", ")} is switched off.` : "Open a game."
    : kept ? "It is in your clips." : `${held === 1 ? "second" : "seconds"} of ${now.game ?? "your game"}`));
  $("mute").hidden = settings.mic.enabled || !settings.enabled;
  $("update").hidden = !now.update;
  $("update").disabled = now.updating;
  text($("update"), now.updating ? "Downloading the update" : `Update to ${now.update}`);
  blocks.className = kept ? "kept" : idle && settings.enabled ? "wait" : "";
  [...blocks.children].forEach((b, i) => (b.className = i < lit ? i === lit - 1 && lit < 20 ? "on new" : "on" : ""));
  $("keep").disabled = idle || busy;
  text($("keepText"), kept ? "Kept" : "Keep");
  text($("hint"), keys(" + "));

  text(noise.about, { off: "Your voice as the microphone hears it.", starting: "Starting.", active: "Running now.", failed: "It failed, so the original sound is being recorded.", idle: settings.mic.noise_cancellation ? "Quiets fans, hiss and keys." : "Your voice as the microphone hears it." }[now.noise]);
  noise.about.className = now.noise === "failed" ? "bad" : "";

  text(clipThat.about, now.listening ? "Listening now." : "Keeps a clip while you play. Heard on this computer only.");

  const c = now.cost, lines = [["Processor", c.cpu === null ? "measuring" : c.cpu.toFixed(1) + "%"], ["Memory", size(c.memory_mb)]];
  if (c.encoder !== null) lines.push(["Video encoder in use", c.encoder.toFixed(0) + "%"]);
  if (!idle) lines.push(["Encoder", now.encoder ?? "starting"], ["Frame rate", `${now.fps.toFixed(0)} of ${now.target_fps}`], ["Dropped frames", String(now.dropped)],
    ["Held in memory", `${held} of ${length} s, ${size(now.buffer_mb)}`], ["Game sound", now.game_silent ? "silent" : "on"], ["Your voice", now.mic ? "on" : "off"]);
  numbers.replaceChildren(...lines.flatMap(([a, b]) => [el("span", { textContent: a }), el("b", { textContent: b })]));
}
async function keep() {
  if (busy) return;
  busy = true;
  drawStatus();
  await invoke("save_clip").catch(() => {});
  busy = false;
  refresh().catch(tell);
}
$("keep").onclick = keep;
$("update").onclick = () => {
  now.updating = true;
  drawStatus();
  invoke("update_now").catch((err) => { tell(err); refresh().catch(tell); });
};

// Clips.
let filter = "", selected = null, from = 0, to = 0, copied = false;
const when = (ms) => {
  const d = new Date(ms), day = (x) => new Date(x).setHours(0, 0, 0, 0), days = Math.round((day(Date.now()) - day(ms)) / 864e5);
  const time = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return `${days === 0 ? "Today" : days === 1 ? "Yesterday" : d.toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" })}, ${time}`;
};
const nameOf = (c) => c.title ?? `${c.game ?? "Clip"}, ${when(c.created_ms).split(", ").pop()}`;
const shown = () => clips.filter((c) => (!filter || c.game === filter) && `${nameOf(c)} ${c.game ?? ""}`.toLowerCase().includes($("search").value.trim().toLowerCase()));
async function loadClips() {
  try { [clips, games] = await Promise.all([invoke("clips"), invoke("known_games")]); } catch (e) { return tell(e); }
  if (selected) selected = clips.find((c) => c.id === selected.id) ?? null;
  text($("count"), String(clips.length));
  $("more").hidden = !clips.length;
  $("latest").replaceChildren(...clips.slice(0, 3).map((c) => { const a = el("a", { href: `#clip/${c.id}`, title: nameOf(c) }, image(c)); a.setAttribute("aria-label", nameOf(c)); return a; }));
  const played = [...new Set(clips.map((c) => c.game).filter(Boolean))].sort();
  if (!played.includes(filter)) filter = "";
  $("game").replaceChildren(el("option", { value: "", textContent: "All games" }), ...played.map((g) => el("option", { value: g, textContent: g })));
  $("game").value = filter;
  $("game").hidden = played.length < 2;
  drawClips();
}
function drawClips() {
  $("rows").replaceChildren(...shown().map((c) => el("a", { className: "item", href: `#clip/${c.id}` }, image(c),
    el("span", {}, el("strong", { textContent: nameOf(c) }), el("span", { textContent: `${short(c.seconds)}, ${when(c.created_ms)}` })))));
  if (!$("rows").children.length) $("rows").append(el("p", { textContent: clips.length ? "No clip matches." : `Nothing kept yet. Press ${keys(" + ")} in a game.` }));
  if (selected && !$("title").isContentEditable) { text($("title"), nameOf(selected)); press($("star"), selected.favourite); }
}
$("game").onchange = () => { filter = $("game").value; drawClips(); };
$("search").oninput = drawClips;
const video = $("video");
function open(clip) {
  if (clip && clip.id === selected?.id) return;
  selected = clip ?? null;
  $("title").removeAttribute("contenteditable");
  video.pause();
  if (!clip) { video.removeAttribute("src"); video.load(); return; }
  text($("title"), nameOf(clip));
  press($("star"), clip.favourite);
  from = 0; to = clip.seconds; copied = false;
  video.src = convertFileSrc(clip.path);
  drawTrim();
}
video.onloadedmetadata = () => { if (!selected) return; if (from === 0 && to === selected?.seconds) to = video.duration; selected.seconds = video.duration; drawTrim(); };
video.onerror = () => selected && video.getAttribute("src") && tell("This clip cannot be played. The file may be damaged.");
function drawTrim() {
  if (!selected) return;
  const n = selected.seconds, at = video.currentTime || 0, l = from > 0.05, r = to < n - 0.05;
  [...$("track").children].forEach((b, i) => b.classList.toggle("on", (i + 0.5) / 40 * n >= from && (i + 0.5) / 40 * n <= to));
  $("seek").max = n;
  $("seek").value = at;
  text($("time"), `${clock(at)} / ${clock(Math.round(n))}`);
  text($("range"), l || r ? `Keeping ${clock(from)} to ${clock(to)}, ${inWords(Math.round(to - from))}` : `${short(n)}, ${size(selected.size_mb)}, ${when(selected.created_ms)}`);
  $("trim").hidden = !(l || r);
  $("trim").disabled = !(l || r) || !!copied;
  text($("trim"), copied === true ? "Saved" : "Save copy");
  draw($("play"), video.paused ? "play" : "pause");
  $("play").setAttribute("aria-label", video.paused ? "Play" : "Pause");
}
const follow = () => {
  if (video.paused) return;
  if (to < selected.seconds - 0.05 && video.currentTime >= to) { video.pause(); video.currentTime = from; }
  drawTrim();
  requestAnimationFrame(follow);
};
video.onplay = follow;
video.onpause = video.onseeked = drawTrim;
$("play").onclick = video.onclick = () => {
  if (!video.paused) return video.pause();
  if (video.ended || video.currentTime >= to - 0.05) video.currentTime = from;
  video.play().catch(tell);
};
$("seek").oninput = () => { video.currentTime = Number($("seek").value); drawTrim(); };
const SHORTEST = 1;
$("start").onclick = () => { from = Math.max(0, Math.min(video.currentTime, to - SHORTEST)); copied = false; drawTrim(); };
$("end").onclick = () => { to = Math.min(selected.seconds, Math.max(video.currentTime, from + SHORTEST)); copied = false; drawTrim(); };
$("trim").onclick = async () => {
  const clip = selected;
  copied = "now";
  drawTrim();
  try {
    await invoke("trim_clip", { id: clip.id, fromMs: Math.round(from * 1000), toMs: Math.round(to * 1000) });
    if (selected?.id === clip.id) copied = true;
  } catch (e) { copied = false; tell(e); }
  await loadClips();
  drawTrim();
};
$("folder").onclick = () => invoke("open_folder", { id: selected.id }).catch(tell);
$("star").onclick = () => invoke("favourite", { id: selected.id, on: !selected.favourite }).then(loadClips, tell);
$("trash").onclick = async () => {
  const clip = selected;
  open(null); // lets go of the file first
  location.hash = "#clips";
  try {
    await invoke("delete_clip", { id: clip.id });
    toast("Moved to the Recycle Bin", "Undo", async () => {
      try { await invoke("restore_clip", { id: clip.id }); } catch (e) { tell(e); }
      await loadClips();
    });
  } catch (e) { tell(e); }
  await loadClips();
};
// The clip's name is edited where it stands.
const title = $("title");
const rename = () => { if (!title.isContentEditable) { title.setAttribute("contenteditable", "plaintext-only"); title.focus(); getSelection().selectAllChildren(title); } };
title.onclick = rename;
title.onkeydown = (e) => {
  if (e.key !== "Enter" && e.key !== "Escape") return;
  e.preventDefault();
  if (!title.isContentEditable) return e.key === "Enter" && rename();
  if (e.key === "Escape") title.textContent = nameOf(selected);
  title.blur();
};
title.onblur = async () => {
  if (!title.isContentEditable) return;
  title.removeAttribute("contenteditable");
  title.scrollLeft = 0;
  const name = title.textContent.trim();
  if (selected && name !== nameOf(selected)) await invoke("rename_clip", { id: selected.id, title: name }).catch(tell);
  loadClips();
};

// Games.
async function loadGames() {
  try { games = await invoke("known_games"); } catch (e) { return tell(e); }
  const lines = games.map((name) => {
    const mine = settings.custom_games.some((g) => g.name === name), on = !settings.disabled_games.includes(name), running = now?.game === name || now?.ignored.includes(name);
    const toggle = el("button", { className: "switch", onclick: () => change((s) => (s.disabled_games = on ? [...s.disabled_games, name] : s.disabled_games.filter((g) => g !== name))).then(loadGames), data: { role: "switch", "aria-label": "Hold clips in " + name, "aria-checked": String(on) } });
    const line = el("div", { className: on ? "game" : "game off" }, image(clips.find((c) => c.game === name)),
      el("div", {}, el("strong", { textContent: name }), el("div", { textContent: running ? "Running now" : mine ? "Added by you" : "Found on this PC" })));
    if (mine) line.append(button("Remove", () => change((s) => { s.custom_games = s.custom_games.filter((g) => g.name !== name); s.disabled_games = s.disabled_games.filter((g) => g !== name); }).then(loadGames), "key"));
    line.append(toggle);
    return line;
  });
  gamePage.replaceChildren(...lines, row("Add a game", "Most are found by themselves.", button("Choose", addGame)));
}
async function addGame() {
  const path = await invoke("pick_file");
  if (!path) return;
  const name = el("input", { value: path.split("\\").pop().replace(/\.exe$/i, ""), maxLength: 80, data: { "aria-label": "Name of the game" } });
  const add = async () => {
    const n = name.value.trim();
    if (!n) return name.focus();
    await change((s) => (s.custom_games = [...s.custom_games.filter((g) => g.path !== path && g.name !== n), { name: n, path }]));
    loadGames();
  };
  name.onkeydown = (e) => e.key === "Enter" && add();
  gamePage.lastChild.replaceWith(el("div", { className: "game" }, el("div", {}, name), button("Cancel", loadGames, "key"), button("Add", add, "key")));
  name.select();
}

// Microphones and speakers come and go.
async function devices() {
  if (document.hidden || $("settings").hidden) return;
  const d = await invoke("devices").catch((e) => ({ inputs: [], mic_problem: String(e) }));
  const usual = d.inputs.find((i) => i.is_default), chosen = d.inputs.find((i) => i.id === settings.mic.device);
  if (document.activeElement !== mic) {
    const options = [["", "Windows default"], ...d.inputs.map((i) => [i.id, i.name])];
    if (settings.mic.device && !chosen) options.push([settings.mic.device, "Not connected"]);
    mic.replaceChildren(...options.map(([value, name]) => el("option", { value, textContent: name })));
    mic.value = settings.mic.device;
  }
  const say = (line, problem, usualText) => { text(line, problem ?? usualText); line.className = problem ? "bad" : ""; };
  const name = (chosen ?? usual)?.name;
  say(voiceVolume.about, null, name ? name + "." : "No microphone.");
  say(micRow.about, d.mic_problem, "The one your voice comes from.");
  say(gameVolume.about, d.output_problem, "What the game plays.");
}

(async () => {
  settings = await invoke("get_settings");
  await loadClips();
  sync();
  await refresh();
  route();
  setInterval(() => refresh().catch(() => {}), 1000);
  setInterval(devices, 5000);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) { refresh(); loadClips(); } });
})().catch(tell);
