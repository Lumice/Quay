<script>
  import { onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import {
    ListOrdered,
    ListPlus,
    ArrowUp,
    ArrowDown,
    Trash2,
    Gauge,
    RefreshCw,
    FolderOpen,
    ChevronDown,
    ChevronRight,
    Settings2,
    Minus,
    Square,
    X,
    Search,
    ExternalLink,
    Folder,
    FolderInput,
    ArrowDownToLine,
    HardDrive,
    ShieldCheck,
    Check,
    Pause,
    Play,
    File,
    FileCode2,
    FileMusic,
    FileImage,
    FileText,
    FileArchive,
    Network,
    History,
  } from "@lucide/svelte";
  import CheckBox from "./Check.svelte";
  import logo from "../icons/quay.svg?raw";
  import { apply } from "./theme.js";
  const win = getCurrentWindow();
  function stored(k, fallback) {
    try {
      const value = JSON.parse(localStorage.getItem(k) || "null");
      if (Array.isArray(fallback))
        return Array.isArray(value)
          ? value.filter(
              (v) =>
                v &&
                typeof v.name === "string" &&
                typeof (k === "recent" ? v.path : v.dest) === "string",
            )
          : fallback;
      return typeof value === typeof fallback ? value : fallback;
    } catch {
      return fallback;
    }
  }
  function save(k, v) {
    localStorage.setItem(k, JSON.stringify(v));
  }
  export let info;
  const name = info.name;
  const linux = info.linux;
  let palette = info.palette,
    mode = info.light ? "Light" : stored("mode", "Dark"),
    accent = /^#[a-f0-9]{6}$/i.test(stored("accent", ""))
      ? stored("accent", "")
      : "",
    artEnabled = stored("art", true);
  let recent = stored("recent", []),
    history = stored("history", []),
    cdn = stored("cdn", ""),
    https = stored("https", false);
  let depots = [],
    archive,
    view,
    path = "",
    dest = "",
    free = null,
    folderExists = false,
    art = "",
    query = "",
    only = false,
    depot = null,
    platform = "All",
    skip = false;
  // The depot rail can have hundreds of rows on an archive with language packs.
  const railRow = 96;
  let rail,
    railHeight = 500,
    railTop = 0;
  $: virtualRail = depots.length > 32;
  $: railStart = virtualRail
    ? Math.max(0, Math.floor(railTop / railRow) - 3)
    : 0;
  $: railRows = virtualRail
    ? depots.slice(railStart, railStart + Math.ceil(railHeight / railRow) + 7)
    : depots;
  function resetRail() {
    railTop = 0;
    if (rail) rail.scrollTop = 0;
  }
  let rows = [],
    first = 0,
    list,
    scrollTop = 0,
    viewport = 400,
    seq = 0,
    revision = 0;
  let autoUpdates = stored("autoUpdates", true),
    checking = false,
    updating = false,
    available = "",
    updateStatus = "",
    installed = false;
  async function checkUpdates(manual = false) {
    if (checking || updating || installed) return;
    checking = true;
    updateStatus = "";
    try {
      available = (await invoke("check_update")) || "";
      save("updateChecked", Date.now());
      if (!available) updateStatus = "Quay is up to date.";
    } catch (e) {
      if (manual) updateStatus = String(e);
    } finally {
      checking = false;
    }
  }
  async function installUpdate() {
    if (!available || busy || updating || checking) return;
    updating = true;
    try {
      await invoke("install_update", { version: available });
      installed = true;
      available = "";
      updateStatus = "Update installed. Close and reopen Quay to use it.";
    } catch (e) {
      updateStatus = String(e);
    } finally {
      updating = false;
    }
  }
  let resolving = false;
  let queue = [],
    active = null,
    submitting = false,
    stopping = false,
    rate = 0,
    rateInput = 0,
    queueError = "";
  $: locked =
    updating ||
    resolving ||
    opening ||
    submitting ||
    (busy && active?.source === path);
  $: showingJob = active?.source === path;
  const toMiB = (bytes) => Number((bytes / 1048576).toFixed(4));
  let busy = false,
    opening = false,
    paused = false,
    closing = false,
    drag = false,
    modal = "",
    error = "",
    status = "",
    stats = {},
    done = {},
    logs = [],
    speed = 0,
    graph = [],
    verify = false;
  let pathWidth = 380,
    editing = false,
    destInput;
  const ruler = document.createElement("canvas").getContext("2d");
  function folders(path, width, font) {
    const parts = path.split("/");
    const file = parts.pop();
    if (!parts.length) return "";
    ruler.font = "12px " + (font || '"Inter Variable"') + ",sans-serif";
    const room = width - ruler.measureText(file).width - 4;
    if (room < 20) return "";
    const original = parts.join("/") + "/";
    if (ruler.measureText(original).width < room) return original;
    let tail = "…/";
    for (const part of parts.reverse()) {
      const longer = "…/" + part + "/" + tail.substring(2);
      if (ruler.measureText(longer).width >= room) break;
      tail = longer;
    }
    return tail;
  }
  function compact(p, width) {
    const parts = p.replaceAll("\\", "/").split("/").filter(Boolean);
    const tail = parts.slice(-2).join("/");
    return p.length < (width < 300 ? 14 : 21)
      ? p
      : tail.length <= (width < 300 ? 12 : 18)
        ? "…/" + tail
        : "…/" + parts.at(-1);
  }
  async function editDestination() {
    editing = true;
    await tick();
    destInput.focus();
    destInput.select();
  }
  let previous = 0,
    last = 0,
    started = 0,
    filter,
    themeTimer,
    progressTimer;
  const number = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 })
    .format;
  const size = (n) => {
    if (n == null) return "—";
    const i = n ? Math.min(4, Math.floor(Math.log(n) / Math.log(1024))) : 0;
    return number(n / 1024 ** i) + " " + ["B", "KB", "MB", "GB", "TB"][i];
  };

  const base = (p) => p.split(/[\\/]/).pop();
  const duration = (s) =>
    s < 60
      ? Math.ceil(s) + "s"
      : Math.floor(s / 60) + "m " + Math.floor(s % 60) + "s";
  const fail = (e) => {
    error = String(e);
    logs = [...logs, error];
  };
  const kind = (p) =>
    /\.(dll|exe|so|sh|bat|cmd)$/i.test(p)
      ? FileCode2
      : /\.(png|jpe?g|bmp|tga|ico)$/i.test(p)
        ? FileImage
        : /\.(wav|ogg|mp3|bank)$/i.test(p)
          ? FileMusic
          : /\.(txt|ini|cfg|json|xml|csv|log)$/i.test(p)
            ? FileText
            : /\.(pak|zip|bundle|cab|vpk)$/i.test(p)
              ? FileArchive
              : File;
  $: apply(mode, accent, palette);
  $: percent = stats.total
    ? Math.min(100, (stats.done / stats.total) * 100)
    : 0;
  $: valid =
    !cdn ||
    (cdn.length <= 259 &&
      cdn.split(":").length <= 2 &&
      cdn
        .split(":")[0]
        .split(".")
        .every((p) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(p)) &&
      (!cdn.includes(":") ||
        (/^\d+$/.test(cdn.split(":")[1]) &&
          +cdn.split(":")[1] > 0 &&
          +cdn.split(":")[1] < 65536)));
  async function rememberServer() {
    await tick();
    if (valid) save("cdn", cdn);
  }
  $: if (archive && artEnabled && archive.app) artwork(archive.app);
  $: if (!artEnabled) art = "";
  async function artwork(id) {
    try {
      let src = await invoke("art", { id });
      if (archive?.app === id && artEnabled) art = src;
    } catch {
      if (archive?.app === id) art = "";
    }
  }
  async function snapshot() {
    const v = ++seq;
    let start = Math.max(0, Math.floor(scrollTop / 36) - 12);
    const next = await invoke("page", {
      start,
      len: Math.ceil(viewport / 36) + 28,
    });
    if (v === seq) {
      rows = next;
      first = start;
    }
  }
  function scrolled() {
    if (!list) return;
    scrollTop = list.scrollTop;
    if (
      scrollTop < first * 36 ||
      (scrollTop + viewport > (first + rows.length - 4) * 36 &&
        first + rows.length < view.matched)
    )
      snapshot();
  }
  async function update(action = {}, reset = false) {
    if (!archive) return;
    if (reset && list) {
      list.scrollTop = 0;
      scrollTop = 0;
    }
    const id = ++revision;
    const result = await invoke("change", {
      start: Math.max(0, Math.floor(scrollTop / 36) - 6),
      len: Math.ceil(viewport / 36) + 14,
      query: { depot, search: query, only, platform, skip },
      action,
    });
    if (id !== revision || !result) return;
    ++seq;
    if (result.depots) depots = result.depots;
    view = result;
    skip = !!view.skip;
    first = result.first;
    rows = result.rows;
    if (scrollTop > view.matched * 36) scrollTop = 0;
  }
  async function load(p, planned = null) {
    if (!p || opening || submitting || resolving || updating) return;
    ++revision;
    ++seq;
    opening = true;
    modal = "";
    error = "";
    try {
      const loadTime = performance.now();
      const a = await invoke("load", {
        path: p,
        platform: stored("platform", "Auto"),
        queued: planned?.id ?? null,
      });
      archive = a;
      view = a.view;
      resetRail();
      depots = view.depots;
      platform = view.platform;
      path = p;
      dest = planned?.dest ?? a.dest;
      if (planned) {
        // Older queue entries may include several OS variants of one DLC.
        planned.count = view.count;
        planned.bytes = view.bytes;
      }
      cdn = planned?.cdn ?? stored("cdn", "");
      https = planned?.https ?? stored("https", false);
      art = "";
      query = "";
      depot = null;
      only = false;
      skip = !!view.skip;
      done = {};
      if (!busy) {
        stats = {};
        logs = [...a.warnings];
        status = "";
        speed = 0;
        graph = [];
      }
      recent = [
        { path, name: a.name },
        ...recent.filter((x) => x.path !== p),
      ].slice(0, 6);
      save("recent", recent);
      if (a.warnings.length) error = a.warnings[0];
      if (list) list.scrollTop = 0;
      scrollTop = 0;
      await tick();
      viewport = list.clientHeight;
      pathWidth = list.clientWidth - 184;
      await snapshot();
      space();
      await tick();
      a.openMs = performance.now() - loadTime;
      if (!busy) win.setTitle(a.name + " — " + name);
    } catch (e) {
      fail(e);
    } finally {
      opening = false;
    }
  }
  async function pick(folder = false) {
    if (opening || submitting || (folder && locked)) return;
    const p = await invoke("pick", { folder });
    if (folder && p) {
      dest = p;
      space();
    } else if (!folder) await load(p);
  }
  async function space() {
    const path = dest;
    const value = await invoke("free", { path });
    if (path === dest) {
      free = value.available;
      folderExists = value.exists;
    }
  }
  async function resolveChoice(index) {
    await update({ kind: "prefer", id: index });
    if (!view.conflict) modal = "";
  }
  async function lookupPlatforms() {
    if (locked) return;
    resolving = true;
    error = "";
    try {
      const data = await invoke("lookup_platforms", { id: archive.app });
      resetRail();
      archive.systems = data.systems;
      platform = data.platform;
      depot = null;
      await update({ kind: "refresh" }, true);
      if (!view.conflict) modal = "";
      else if (platform === "All" && data.systems.length > 1)
        error = "Select a platform to filter the updated list.";
      else error = "Some files still overlap. Choose which depot to keep.";
    } catch (e) {
      fail(e);
    } finally {
      resolving = false;
    }
  }
  function selectOS(os) {
    resetRail();
    platform = os;
    save("platform", os);
    depot = null;
    update({}, true);
  }
  function key(e) {
    if (e.key === "Escape") {
      if (resolving || updating) return;
      if (!modal && !error && !locked && view?.highlighted) update();
      cancelRange();
      modal = "";
      error = "";
      return;
    }
    if (e.ctrlKey && e.key === "o") {
      e.preventDefault();
      pick();
      return;
    }
    if (modal || !archive || e.target instanceof HTMLInputElement) return;
    if (e.ctrlKey && e.key === "f") {
      e.preventDefault();
      filter.focus();
    }
    if (!locked && e.ctrlKey && e.key === "a") {
      e.preventDefault();
      list.focus();
      update({ kind: "all" });
    }
    if (
      !locked &&
      e.code === "Space" &&
      !(e.target instanceof HTMLButtonElement)
    ) {
      e.preventDefault();
      update({ kind: "space" });
    }
  }
  let range = null,
    scrollFrame = 0;
  function beginRange(i, e) {
    if (locked || e.button !== 0 || e.pointerType === "touch") return;
    list.focus({ preventScroll: true });
    if (e.shiftKey || e.ctrlKey || e.metaKey) return;
    list.setPointerCapture(e.pointerId);
    range = { from: i, to: i, pointer: e.pointerId };
  }
  function moveRange(e) {
    if (!range || range.pointer !== e.pointerId) return;
    const rect = list.getBoundingClientRect();
    const y = e.clientY - rect.top;
    const outside = y < 0 ? y : Math.max(0, y - rect.height);
    cancelAnimationFrame(scrollFrame);
    if (outside) {
      const before = list.scrollTop;
      list.scrollTop +=
        Math.sign(outside) * Math.min(32, 4 + Math.abs(outside) / 3);
      if (list.scrollTop !== before)
        scrollFrame = requestAnimationFrame(() => moveRange(e));
    }
    const offset = Math.min(rect.height - 1, Math.max(0, y));
    range.to = Math.min(
      view.matched - 1,
      Math.floor((list.scrollTop + offset) / 36),
    );
  }
  function cancelRange() {
    cancelAnimationFrame(scrollFrame);
    if (range && list?.hasPointerCapture(range.pointer))
      list.releasePointerCapture(range.pointer);
    range = null;
  }
  function endRange(e) {
    if (!range || range.pointer !== e.pointerId) return;
    const { from, to } = range;
    cancelRange();
    update({ kind: "highlight", from, id: to });
  }
  function highlight(i, e) {
    if (locked) return;
    // Unmodified mouse selections are committed on pointerup, including drags.
    if (
      e.detail &&
      !e.shiftKey &&
      !e.ctrlKey &&
      !e.metaKey &&
      e.pointerType !== "touch"
    )
      return;
    list.focus({ preventScroll: true });
    update({
      kind: "highlight",
      id: i,
      ctrl: e.ctrlKey || e.metaKey,
      shift: e.shiftKey,
    });
  }
  function group(kind, value = false) {
    list.focus({ preventScroll: true });
    update({ kind, value });
  }
  async function poll() {
    const current = active;
    const v = await invoke("progress", {
      ids: showingJob ? rows.map((r) => r.id) : [],
    });
    if (!busy || current !== active || !v) return;
    stats = v.stats;
    done = v.files;
    let t = performance.now();
    if (t - last > 400) {
      speed = paused ? 0 : ((stats.received - previous) * 1000) / (t - last);
      previous = stats.received;
      last = t;
      graph = [...graph.slice(-49), speed];
    }
    const phase = stopping ? "Stopping" : paused ? "Paused" : stats.phase;
    if (phase && phase !== status) {
      status = phase;
      logs = [...logs, phase];
    }
    win.setTitle(Math.floor(percent) + "% · " + active.name + " — " + name);
  }
  function applyPlan(plan) {
    queue = plan.jobs;
    rate = plan.rate;
    queueError = "";
    return plan;
  }
  async function editQueue(action = "list", value = 0) {
    const plan = await invoke("queue_edit", { action, value });
    return applyPlan(plan);
  }
  async function editJob(action, id) {
    try {
      await editQueue(action, id);
    } catch (e) {
      fail(e);
    }
  }
  async function applyLimit(value) {
    const next = Math.round(Number(value) * 1048576);
    if (
      !Number.isFinite(next) ||
      next < 0 ||
      next > 100000000000 ||
      (next > 0 && next < 1024)
    ) {
      fail(
        "Enter a positive rate of at least 0.001 MiB/s, or 0 for unlimited.",
      );
      return;
    }
    try {
      await editQueue("rate", next);
      rateInput = toMiB(next);
      error = "";
    } catch (e) {
      fail(e);
    }
  }
  async function enqueue(runNow = false) {
    if (locked || !view?.count || !valid || !dest) return;
    if (view.conflict) {
      show("conflict");
      return;
    }
    submitting = true;
    error = "";
    try {
      applyPlan(await invoke("enqueue", { source: path, dest, cdn, https }));
      if (!runNow) show("queue");
    } catch (e) {
      fail(e);
      return;
    } finally {
      submitting = false;
    }
    if (runNow) await start(false, true);
  }
  async function start(check = false, immediate = false) {
    if (busy || submitting || opening || (check ? !view?.count : !queue.length))
      return;
    if (check && view?.conflict) {
      show("conflict");
      return;
    }
    busy = true;
    stopping = false;
    error = "";
    modal = "";
    verify = check;
    let follow = !archive || immediate;
    try {
      do {
        const current = check
          ? { source: path, name: archive.name, dest, bytes: view.bytes }
          : queue[0];
        active = current;
        paused = false;
        stats = {};
        speed = previous = 0;
        graph = [];
        done = {};
        status = "Checking";
        if (
          !check &&
          !immediate &&
          (follow || path === current.source) &&
          !opening
        ) {
          await load(current.source, current);
        }
        immediate = false;
        if (stopping || closing) break;
        started = last = performance.now();
        logs = [
          ...logs,
          (check ? "Verify" : "Download") +
            " · " +
            current.name +
            " · " +
            current.dest,
        ];
        progressTimer = setInterval(poll, 90);
        let ok = false;
        try {
          const result = await invoke("transfer", {
            id: current.id ?? null,
            dest: current.dest,
          });
          status = result.status;
          stats = result.stats;
          if (stats.examples?.length) logs = [...logs, ...stats.examples];
          ok = true;
        } catch (e) {
          status =
            stopping || String(e).includes("Stopped")
              ? "Stopped"
              : "Transfer failed";
          if (status !== "Stopped") fail(e);
        } finally {
          clearInterval(progressTimer);
          done = {};
          speed = 0;
          logs = [...logs, status];
          history = [
            {
              name: current.name,
              dest: current.dest,
              status,
              bytes: ok ? stats.total : current.bytes,
              time: Date.now(),
              seconds: (performance.now() - started) / 1000,
            },
            ...history,
          ].slice(0, 40);
          save("history", history);
          if (dest) space();
        }
        if (check) break;
        const plan = await editQueue();
        if (!ok || !plan.running || closing || stopping) break;
        follow = path === current.source;
      } while (queue.length);
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
      active = null;
      paused = false;
      stopping = false;
      win.setTitle(archive ? archive.name + " — " + name : name);
      if (!archive && queue.length && modal !== "queue") show("queue");
      if (closing) win.destroy();
    }
  }
  async function control(value) {
    if (stopping) return;
    stopping = value === 2;
    try {
      await invoke("control", { value });
      paused = value === 1;
    } catch (e) {
      if (busy) fail(e);
    }
  }
  function show(panel) {
    if (panel === "queue") rateInput = toMiB(rate);
    modal = modal === panel ? "" : panel;
  }
  function folder(p) {
    invoke("reveal", { path: p }).catch(fail);
  }
  onMount(() => {
    let stopDrop, stopClose, observer;
    async function boot() {
      stopDrop = await win.onDragDropEvent((e) => {
        drag = ["enter", "over"].includes(e.payload.type);
        if (e.payload.type === "drop") {
          if (e.payload.paths.length === 1) load(e.payload.paths[0]);
          else
            fail(
              "Open one archive at a time and add each selection to the queue.",
            );
        }
      });
      stopClose = await win.onCloseRequested((e) => {
        if (updating) {
          e.preventDefault();
          return;
        }
        if (busy) {
          e.preventDefault();
          modal = "close";
        }
      });
      observer = new ResizeObserver(() => {
        if (list) {
          pathWidth = list.clientWidth - 184;
          if (viewport !== list.clientHeight) {
            viewport = list.clientHeight;
            snapshot();
          }
        }
      });
      observer.observe(document.body);
      themeTimer = setInterval(async () => {
        if (mode === "System") palette = await invoke("palette");
      }, 650);
      await tick();
      requestAnimationFrame(() => invoke("ready", { report: "window" }));
      let saved;
      try {
        saved = await editQueue();
      } catch (e) {
        queueError = String(e);
      }
      if (
        autoUpdates &&
        !info.offlineUpdates &&
        Date.now() - stored("updateChecked", 0) > 86400000
      )
        void checkUpdates();
      if (info.path) await load(info.path);
      if (saved?.running && queue.length) {
        logs = ["Recovering interrupted download"];
        await start();
      } else if (queue.length && !info.path) show("queue");
      if (info.measure) await smoke();
    }
    boot().catch(fail);
    return () => {
      cancelRange();
      stopDrop?.();
      stopClose?.();
      clearInterval(themeTimer);
      clearInterval(progressTimer);
      observer?.disconnect();
    };
  });
  async function smoke() {
    await tick();
    if (!view) return;
    await new Promise((resolve) =>
      requestAnimationFrame(() => requestAnimationFrame(resolve)),
    );
    const sample = async (fn) => {
      let t = performance.now();
      await fn();
      await tick();
      return performance.now() - t;
    };
    const search = [],
      check = [];
    for (let s of ["a", "ar", "arm", "arms", "arm", "ar", "a", ""]) {
      search.push(
        await sample(() => {
          query = s;
          return update({}, true);
        }),
      );
      check.push(
        await sample(() =>
          update({
            kind: "depot",
            id: depots[0].index,
            value: s.length % 2 === 0,
          }),
        ),
      );
    }
    let frames = [];
    for (let n = 0; n <= 120; n++) {
      list.scrollTop = n * 72;
      frames.push(await new Promise((r) => requestAnimationFrame(r)));
    }
    let fps = 120000 / (frames.at(-1) - frames[0]);
    list.scrollTop = 0;
    await update({}, true);
    await update({ kind: "highlight", id: 1 });
    await update({ kind: "highlight", id: 4, shift: true });
    await update({ kind: "highlight", id: 3, ctrl: true });
    const initial = view.count;
    await update({ kind: "space" });
    const toggled = initial - view.count;
    await update({ kind: "space" });
    await update({}, true);
    await invoke("ready", {
      report: JSON.stringify({
        archive: archive.ms,
        openMs: archive.openMs,
        toggled,
        files: view.matched,
        search,
        check,
        fps,
      }),
    });
  }
</script>

<svelte:window on:keydown={key} />
<div class="shell">
  <header data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <span class="mark">{@html logo}</span>{name}
    </div>
    <div class="open">
      <button
        on:click={() => pick()}
        disabled={submitting || opening}
        title="Open archive (Ctrl+O)"
      >
        <FolderOpen /> Open
      </button>
      <button
        title="Recent sources"
        aria-label="Recent sources"
        disabled={submitting || opening}
        on:click={() => show("recent")}
      >
        <ChevronDown />
      </button>
    </div>
    <div class="spacer" data-tauri-drag-region></div>
    <button
      class:current-update={!!available}
      title="Updates"
      aria-label="Updates"
      on:click={() => show("updates")}
    >
      <RefreshCw />{#if available}Update{/if}
    </button>
    <button
      class="queue-open"
      title="Download queue and bandwidth"
      on:click={() => show("queue")}
    >
      <ListOrdered /> Queue{#if queue.length}<span>{queue.length}</span>{/if}
    </button>
    <button
      title="Transfer history"
      aria-label="Transfer history"
      on:click={() => show("history")}
    >
      <History />
    </button>
    <button
      title="Appearance"
      aria-label="Appearance"
      on:click={() => show("settings")}
    >
      <Settings2 />
    </button>
    <div class="windows">
      <button title="Minimize" on:click={() => win.minimize()}>
        <Minus />
      </button><button title="Maximize" on:click={() => win.toggleMaximize()}>
        <Square />
      </button><button title="Close" on:click={() => win.close()}><X /></button>
    </div>
  </header>
  {#if archive}
    <section class="hero" class:art={!!art}>
      {#if art}<div
          class="artwork"
          style:background-image={"url(" + art + ")"}
        ></div>{/if}
      <div class="identity">
        <h1 title={archive.name}>{archive.name}</h1>
        <div class="meta">
          <FileArchive />{base(path)}<i></i> App {archive.app || "—"}<i
          ></i>{archive.totalDepots}
          {archive.totalDepots === 1 ? "depot" : "depots"}
        </div>
      </div>
      {#if archive.systems.length > 1}<div class="tabs">
          {#each ["All", "Windows", "Linux", "macOS"].filter((s) => s === "All" || archive.systems.includes(s)) as os (os)}
            <button
              aria-pressed={platform === os}
              class:chosen={platform === os}
              disabled={locked}
              on:click={() => selectOS(os)}
            >
              {os}
            </button>{/each}
        </div>{/if}
    </section>
    <main>
      <section class="rail panel">
        <div class="heading">
          <h2>Depots</h2>
          <span>{depots.length}</span>
          <div class="spacer"></div>
          <button
            class:current={depot === null}
            on:click={() => {
              depot = null;
              update({}, true);
            }}
          >
            All files
          </button>
        </div>
        <div
          class="raillist"
          class:virtual={virtualRail}
          bind:this={rail}
          bind:clientHeight={railHeight}
          on:scroll={() => (railTop = rail.scrollTop)}
        >
          {#if virtualRail}<div
              aria-hidden="true"
              style:height={railStart * railRow + "px"}
            ></div>{/if}
          {#each railRows as d (d.index)}
            <div
              class="depot"
              style:height={virtualRail ? railRow + "px" : null}
              class:active={depot === d.index}
              style:--progress={(showingJob &&
              d.selected &&
              stats.depots?.[d.id]
                ? Math.min(100, (stats.depots[d.id] * 100) / d.selected)
                : 0) + "%"}
            >
              <CheckBox
                label={"Check " + d.name}
                checked={d.count > 0 && d.checked === d.count}
                mixed={d.checked > 0 && d.checked < d.count}
                disabled={locked}
                on:click={() => {
                  if (d.redist) skip = false;
                  update({
                    kind: "depot",
                    id: d.index,
                    value: d.checked !== d.count,
                  });
                }}
              />
              <button
                class="depotText"
                title={d.name}
                on:click={() => {
                  depot = depot === d.index ? null : d.index;
                  update({}, true);
                }}
              >
                <b>{d.name}</b>
                <span>
                  <em
                    title={d.inferred ? "Inferred from archive layout" : d.os}
                  >
                    {d.os}{d.inferred ? "*" : ""}
                  </em>{d.id}
                </span>
                <span>
                  {number(d.count)}
                  {d.count === 1 ? "file" : "files"} <i></i>
                  {size(d.bytes)}
                </span>
              </button>
              <button
                class="external"
                title="View depot on SteamDB"
                on:click={() => invoke("steamdb", { id: d.id })}
              >
                <ExternalLink />
              </button>
            </div>
          {/each}
          {#if virtualRail}<div
              aria-hidden="true"
              style:height={Math.max(
                0,
                depots.length - railStart - railRows.length,
              ) *
                railRow +
                "px"}
            ></div>{/if}
        </div>
        {#if depots.some((d) => d.redist)}<label class="skip">
            <input
              type="checkbox"
              disabled={locked}
              bind:checked={skip}
              on:change={async () => {
                await tick();
                update({ kind: "skip" });
              }}
            />Skip redistributables
          </label>{/if}
      </section>
      <section class="files panel">
        <div class="tools">
          <div class="field search">
            <Search /><input
              placeholder="Search files"
              aria-label="Search files"
              bind:this={filter}
              bind:value={query}
              on:input={async () => {
                await tick();
                update({}, true);
              }}
            />{#if query}<button
                title="Clear search"
                on:click={() => {
                  query = "";
                  update({}, true);
                }}
              >
                <X />
              </button>{/if}
          </div>
          <label>
            <input
              type="checkbox"
              bind:checked={only}
              on:change={async () => {
                await tick();
                update({}, true);
              }}
            />Checked only
          </label>
        </div>
        <div class="columns">
          <CheckBox
            label="Check or uncheck visible files"
            checked={view.matched > 0 && view.visibleChecked === view.matched}
            mixed={view.visibleChecked > 0 &&
              view.visibleChecked < view.matched}
            disabled={locked || !view.matched}
            on:click={() =>
              update({
                kind: "visible",
                value: view.visibleChecked !== view.matched,
              })}
          />
          File path
          <div class="spacer"></div>
          Size
        </div>
        <div
          class="filelist"
          bind:this={list}
          tabindex="0"
          role="listbox"
          aria-label="Files"
          aria-multiselectable="true"
          on:scroll={scrolled}
          on:pointermove={moveRange}
          on:pointerup={endRange}
          on:pointercancel={cancelRange}
          on:lostpointercapture={cancelRange}
        >
          <div style:height={view.matched * 36 + "px"}>
            <div style:transform={"translateY(" + first * 36 + "px)"}>
              {#each rows as row, i}
                <div
                  class="row"
                  class:highlight={range
                    ? first + i >= Math.min(range.from, range.to) &&
                      first + i <= Math.max(range.from, range.to)
                    : row.highlight}
                  style:--progress={(((showingJob && done[row.id]) || 0) /
                    (row.bytes || 1)) *
                    100 +
                    "%"}
                >
                  <CheckBox
                    label={row.path}
                    checked={row.checked}
                    disabled={locked}
                    on:click={(e) =>
                      update({
                        kind: "toggle",
                        shift: e.shiftKey,
                        id: row.id,
                        value: !row.checked,
                      })}
                  />
                  <button
                    tabindex="-1"
                    class="filename"
                    title={row.path}
                    aria-pressed={row.highlight}
                    on:pointerdown={(e) => beginRange(first + i, e)}
                    on:click={(e) => highlight(first + i, e)}
                  >
                    <svelte:component this={kind(row.path)} />
                    <span class="path">
                      {#if row.path.includes("/")}<span class="parent">
                          {folders(
                            row.path,
                            pathWidth,
                            mode === "System" ? palette.font : null,
                          )}
                        </span>{/if}<b>{base(row.path)}</b>
                    </span>
                    <span class="bytes">{size(row.bytes)}</span>
                  </button>
                </div>
              {/each}
            </div>
          </div>
          {#if !view.matched}<div class="empty">No matching files</div>{/if}
        </div>
        <div class="count">
          {#if !locked && (range || view.highlighted)}
            <span class="group-count">
              {number(
                range ? Math.abs(range.to - range.from) + 1 : view.highlighted,
              )} highlighted
            </span>
            <div class="spacer"></div>
            <button on:click={() => group("group", true)}>Check</button>
            <button on:click={() => group("group")}>Uncheck</button>
            <button
              class="only-these"
              title="Uncheck all other files on the active platform, including hidden files"
              on:click={() => group("exclusive")}
            >
              Only these
            </button>
            <button
              title="Clear highlights (Esc)"
              aria-label="Clear highlights"
              on:click={() => group("")}
            >
              <X />
            </button>
          {:else}
            {number(view.visibleChecked)} of {number(view.matched)} checked
          {/if}
        </div>
      </section>
      <aside class="panel">
        <div class="summary">
          <h2>Selection</h2>
          <strong>{size(view.bytes)}</strong><span>
            {number(view.count)}
            {view.count === 1 ? "file" : "files"}
          </span>
        </div>
        <div class="options">
          <h3>Destination</h3>
          <div class="field">
            {#if editing}<input
                aria-label="Destination"
                bind:this={destInput}
                bind:value={dest}
                on:blur={() => {
                  editing = false;
                  space();
                }}
                on:keydown={(e) => {
                  if (e.key === "Enter") destInput.blur();
                }}
              />{:else}<button
                class="destination"
                title={dest}
                disabled={locked}
                on:click={editDestination}
              >
                {compact(dest, pathWidth)}
              </button>{/if}<button
              title="Choose destination"
              disabled={locked}
              on:click={() => pick(true)}
            >
              <Folder />
            </button>
          </div>
          <div class="disk" class:warning={free !== null && free < view.bytes}>
            <HardDrive />{free === null
              ? "Space unknown"
              : size(free) + " free"}
          </div>
          {#if free !== null && free < view.bytes}<div class="warning">
              Selection exceeds free space
            </div>{/if}
        </div>
        <div class="options network">
          <h3>Content server</h3>
          <div class="field">
            <Network /><input
              aria-label="CDN override"
              title="CDN host or host:port"
              disabled={locked}
              bind:value={cdn}
              on:input={rememberServer}
              placeholder="Automatic"
            />
          </div>
          {#if !valid}<div class="warning">Use host or host:port</div>{/if}
          <label>
            <input
              disabled={locked}
              type="checkbox"
              bind:checked={https}
              on:change={(e) => save("https", e.target.checked)}
            />Use HTTPS
          </label>
        </div>
        <div class="spacer"></div>
        <button
          class="verify"
          disabled={busy || opening || !view.count || !dest}
          on:click={() => start(true)}
        >
          <ShieldCheck /> Verify files
        </button>
      </aside>
    </main>
    <footer>
      <div class="transfer">
        <div class="info">
          <b title={active?.name}>
            {busy && !showingJob ? active?.name + " · " : ""}{status || "Ready"}
          </b>
          {#if busy}<span>
              {percent.toFixed(1)}%
            </span>{#if !verify && speed > 0}<span>{size(speed)}/s</span><span>
                {duration((stats.total - stats.done) / speed)} left
              </span>{/if}{/if}
        </div>
        <div class="track"><div style:width={percent + "%"}></div></div>
      </div>
      {#if rate}<button
          class="cap"
          title="Change bandwidth limit"
          on:click={() => show("queue")}
        >
          <Gauge />{toMiB(rate)} MiB/s
        </button>{/if}
      <button class="details" on:click={() => show("details")}>
        Details <ChevronRight />
      </button>
      <button
        class="outline"
        on:click={() => folder(active?.dest ?? dest)}
        disabled={!busy && !folderExists}
        title={busy || folderExists
          ? "Open destination"
          : "The destination will be created on download"}
      >
        <FolderOpen /><span>Open folder</span>
      </button>
      {#if !busy || !showingJob}
        <button
          class="outline add-job"
          title="Add selection to queue"
          aria-label="Add selection to queue"
          disabled={locked || !view.count || !valid || !dest}
          on:click={() => enqueue()}
        >
          <ListPlus /><span>Add to queue</span>
        </button>
      {/if}
      {#if busy}
        {#if !verify}<button
            class="outline"
            title={paused ? "Resume" : "Pause"}
            on:click={() => control(paused ? 0 : 1)}
          >
            {#if paused}<Play />{:else}<Pause />{/if}
          </button>{/if}
        <button class="stop" disabled={stopping} on:click={() => control(2)}>
          <Square />Stop
        </button>
      {:else}<button
          class="primary"
          disabled={locked ||
            (!queue.length && (!valid || !view.count || !dest))}
          on:click={() => (queue.length ? start() : enqueue(true))}
        >
          {#if queue.length}<Play />Start queue{:else if view.conflict}Resolve
            files{:else}<ArrowDownToLine />Download{/if}
        </button>{/if}
    </footer>
  {:else}
    <section class="landing">
      <div class="drop">
        <FolderInput />
        <h1>{opening ? "Opening archive…" : "Drop an archive here"}</h1>
        <span>ZIP, Lua or manifest</span>
        <button class="primary" disabled={opening} on:click={() => pick()}>
          <FolderOpen /> Open archive
        </button>
      </div>
      {#if recent.length}<div class="recents">
          <h2>Recent sources</h2>
          {#each recent as r}<button on:click={() => load(r.path)}>
              <FileArchive />{r.name}<span>{base(r.path)}</span>
            </button>{/each}
        </div>{/if}
    </section>
  {/if}
  {#if drag}<div class="overlay">
      <div class="drop"><FolderInput />Drop to open</div>
    </div>{/if}
  {#if modal}
    <div
      class="overlay"
      role="presentation"
      on:mousedown={(e) => {
        if (!updating && !resolving && e.target === e.currentTarget) modal = "";
      }}
    >
      <section class="dialog" role="dialog" aria-modal="true">
        <div class="heading">
          <h2>
            {{
              updates: "Quay " + info.version,
              queue: "Download queue",
              conflict: "Choose a file version",
              recent: "Recent sources",
              history: "Transfer history",
              settings: "Appearance",
              details: "Transfer details",
              close: "Stop transfer and close?",
            }[modal]}
          </h2>
          <div class="spacer"></div>
          <button
            disabled={resolving || updating}
            on:click={() => (modal = "")}
            title="Close dialog"
          >
            <X />
          </button>
        </div>
        {#if modal === "updates"}
          <label>
            <input
              type="checkbox"
              bind:checked={autoUpdates}
              on:change={(e) => save("autoUpdates", e.target.checked)}
            />Check GitHub for updates daily
          </label>
          {#if checking}<p>Checking for updates…</p>
          {:else if updating}<p>Downloading and verifying the update…</p>
          {:else if available}
            <p>Quay {available} is available.</p>
            <p>
              {busy
                ? "Finish the transfer before updating."
                : info.windows
                  ? "Quay will close and start the installer."
                  : "The update takes effect when you reopen Quay."}
            </p>
          {/if}
          {#if updateStatus}<p role="status">{updateStatus}</p>{/if}
          <div class="choices">
            {#if !installed}<button
                class="outline"
                disabled={checking || updating}
                on:click={() => checkUpdates(true)}
              >
                Check now
              </button>{/if}
            {#if available}<button
                class="primary"
                disabled={busy || updating || checking}
                on:click={installUpdate}
              >
                Install update
              </button>{/if}
          </div>
        {:else if modal === "conflict" && view?.conflict}
          <p>These depots contain different versions of the same file.</p>
          <pre>{view.conflict.path}</pre>
          {#if platform === "All" && archive.systems.length > 1}
            <h3>Filter by platform</h3>
            <div class="tabs">
              {#each archive.systems as os (os)}<button
                  disabled={resolving}
                  on:click={() => {
                    modal = "";
                    selectOS(os);
                  }}
                >
                  {os}
                </button>{/each}
            </div>
          {/if}
          <h3>Keep a depot’s copies of overlapping files</h3>
          {#each view.conflict.choices as d}
            <button
              class="entry"
              disabled={resolving}
              on:click={() => resolveChoice(d.index)}
            >
              <div>{d.name}<small>{d.os} · {d.id}</small></div>
              <span>{size(d.size)}</span>
            </button>
          {/each}
          {#if archive.app}
            <p>
              Look up platform and language data on api.steamcmd.net using only
              app ID {archive.app}.
            </p>
            <button
              class="outline"
              disabled={resolving}
              on:click={lookupPlatforms}
            >
              {resolving ? "Looking up…" : "Look up platforms"}
            </button>
          {/if}
        {:else if modal === "queue"}
          {#if queueError}<p class="warning">{queueError}</p>{/if}
          <div class="jobs">
            {#each queue as job, i (job.id)}
              <div class="job" class:current-job={active?.id === job.id}>
                <button
                  class="job-name"
                  title={job.source + " → " + job.dest}
                  on:click={() => load(job.source, job)}
                >
                  <b>{job.name}</b>
                  <small>
                    {active?.id === job.id ? status : job.platform} · {number(
                      job.count,
                    )}
                    {job.count === 1 ? "file" : "files"} · {size(job.bytes)}
                  </small>
                  <small dir="rtl"><bdi>{job.dest}</bdi></small>
                </button>
                {#if active?.id !== job.id}
                  <button
                    title="Move up"
                    disabled={i <= (active?.id ? 1 : 0)}
                    on:click={() => editJob("up", job.id)}
                  >
                    <ArrowUp />
                  </button>
                  <button
                    title="Move down"
                    disabled={i === queue.length - 1}
                    on:click={() => editJob("down", job.id)}
                  >
                    <ArrowDown />
                  </button>
                  <button
                    title="Remove from queue"
                    on:click={() => editJob("remove", job.id)}
                  >
                    <Trash2 />
                  </button>
                {/if}
              </div>
            {:else}<p>No queued downloads</p>{/each}
          </div>
          <form
            class="rate"
            on:submit|preventDefault={() => applyLimit(rateInput)}
          >
            <label for="speed-cap">Bandwidth limit</label>
            <div class="field">
              <input
                id="speed-cap"
                type="number"
                min="0"
                step="any"
                placeholder="Unlimited"
                title="Use 0 for unlimited bandwidth"
                bind:value={rateInput}
              />MiB/s
            </div>
            <button type="submit" class="outline">Apply</button>
          </form>
          <div class="rate-status">
            <span>
              {rate ? toMiB(rate) + " MiB/s" : "Unlimited"}
            </span>
            {#if rate}<button on:click={() => applyLimit(0)}>
                Remove limit
              </button>{/if}
          </div>
          <div class="choices">
            <button on:click={() => pick()} disabled={submitting || opening}>
              <FolderOpen />Open archive
            </button>
            {#if !busy}<button
                class="primary"
                disabled={!queue.length || opening || submitting}
                on:click={() => start()}
              >
                <Play />Start queue
              </button>
            {:else if !verify}<button
                class="primary"
                disabled={stopping}
                on:click={() => control(paused ? 0 : 1)}
              >
                {paused ? "Resume" : "Pause"}
              </button>{/if}
          </div>
        {:else if modal === "settings"}
          <h3>Theme</h3>
          <div class="tabs">
            {#each linux ? ["Dark", "Light", "System"] : ["Dark", "Light"] as option}<button
                class:chosen={mode === option}
                on:click={() => {
                  mode = option;
                  save("mode", mode);
                }}
              >
                {option}
              </button>{/each}
          </div>
          {#if mode !== "System"}<h3>Accent</h3>
            <div class="swatches">
              {#each ["#81e3c2", "#84b8ff", "#b7a0fc", "#ffac88", "#ee879c"] as color}
                <button
                  style:background={color}
                  title={color}
                  on:click={() => {
                    accent = color;
                    save("accent", accent);
                  }}
                >
                  {#if color === (accent || "#81e3c2")}<Check />{/if}
                </button>
              {/each}<input
                type="color"
                aria-label="Custom accent"
                value={accent || "#81e3c2"}
                on:input={(e) => {
                  accent = e.target.value;
                  save("accent", accent);
                }}
              />
            </div>{/if}
          <label>
            <input
              type="checkbox"
              bind:checked={artEnabled}
              on:change={(e) => save("art", e.target.checked)}
            />Show game artwork
          </label>
        {:else if modal === "recent"}
          {#each recent as r}<button
              class="entry"
              title={r.path}
              on:click={() => load(r.path)}
            >
              <FileArchive />{r.name}<span>{base(r.path)}</span>
            </button>{:else}<p>No recent sources</p>{/each}
        {:else if modal === "history"}
          {#each history as h}<button
              class="entry"
              title={h.dest}
              on:click={() => folder(h.dest)}
            >
              <FolderOpen />
              <div>
                {h.name}<small>
                  {h.status} · {size(h.bytes)} · {duration(h.seconds)}
                </small>
              </div>
              <span>{new Date(h.time).toLocaleDateString()}</span>
            </button>{:else}<p>No transfers yet</p>{/each}
        {:else if modal === "close"}
          <p>Completed chunks and queued downloads will be kept.</p>
          <div class="choices">
            <button on:click={() => (modal = "")}>Keep running</button><button
              class="stop"
              on:click={() => {
                closing = true;
                modal = "";
                control(2);
              }}
            >
              Stop and close
            </button>
          </div>
        {:else}
          <h3 title="Stage times add up work across parallel requests">
            Stats
          </h3>
          <div class="info">
            <strong>{size(speed)}/s</strong><span>
              {stats.connections || 0} connections
            </span>
          </div>
          {#if graph.length > 1}<svg
              class="graph"
              viewBox="0 0 300 44"
              preserveAspectRatio="none"
            >
              <polyline
                fill="none"
                stroke="currentColor"
                stroke-width="1.5"
                points={graph
                  .map(
                    (v, i) =>
                      (i * 300) / (graph.length - 1) +
                      "," +
                      (42 - (40 * v) / Math.max(1, ...graph)),
                  )
                  .join(" ")}
              />
            </svg>{/if}
          <p>{stats.server || cdn || "Automatic"}</p>
          {#each [["Network", "network"], ["Decrypt", "decrypt"], ["Decompress + Adler", "expand"], ["Write", "write"], ["Verify", "check"]] as stage}<div
              class="stage"
            >
              {stage[0]}<span>
                {((stats[stage[1]] || 0) * 1000).toFixed(1)} ms
              </span>
            </div>{/each}
          <div class="stage">Reused<span>{size(stats.reused || 0)}</span></div>
          <h3>Log</h3>
          <pre>{logs.join("\n") || "No events yet"}</pre>
        {/if}
      </section>
    </div>
  {/if}
  {#if error}<div class="toast">
      <span>{error}</span><button on:click={() => (error = "")} title="Dismiss">
        <X />
      </button>
    </div>{/if}
</div>
