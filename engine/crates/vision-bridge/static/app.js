"use strict";

const $ = (id) => document.getElementById(id);
let refreshInFlight = false;
let hasLoaded = false;

function text(id, value) {
  const node = $(id);
  if (node) {
    node.textContent = value;
  }
}

function number(value, fallback = "—") {
  return typeof value === "number" && Number.isFinite(value)
    ? new Intl.NumberFormat().format(value)
    : fallback;
}

function shortId(value) {
  if (typeof value !== "string" || value.length === 0) {
    return "—";
  }
  return value.length > 18 ? value.slice(0, 8) + "…" + value.slice(-4) : value;
}

function formatTimestamp(seconds) {
  if (typeof seconds !== "number" || !Number.isFinite(seconds)) {
    return "No verified reading yet";
  }
  const date = new Date(seconds * 1000);
  if (Number.isNaN(date.getTime())) {
    return "No verified reading yet";
  }
  return "Verified " + date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

function formatRecordedAt(value) {
  if (typeof value !== "string" || value.length === 0) {
    return "—";
  }
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return value;
  }
  return date.toLocaleString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit"
  });
}

function setConnection(kind, message) {
  const dot = $("status-dot");
  dot.classList.toggle("live", kind === "live");
  dot.classList.toggle("error", kind === "error");
  text("status-text", message);
}

function toolRow(state) {
  const tools = state.tool_reader && Array.isArray(state.tool_reader.tools)
    ? state.tool_reader.tools
    : [];
  return tools.length > 0 ? tools[0] : null;
}

function renderTool(state) {
  const reader = state.tool_reader || {};
  const row = toolRow(state);
  const active = Boolean(reader.active_id) && row !== null;
  const hasRow = row !== null;
  const current = hasRow ? row.current : null;
  const maximum = hasRow ? row.maximum : null;
  const percent = hasRow && typeof row.percent === "number"
    ? Math.max(0, Math.min(100, row.percent))
    : 0;

  text("tool-heading", hasRow ? row.name : "Waiting for a verified label");
  text("tool-current", number(current, "—"));
  text("tool-max", number(maximum, "—"));
  $("tool-progress").value = percent;
  $("tool-progress").textContent = Math.round(percent) + "%";

  const stateChip = $("tool-state");
  stateChip.textContent = active ? "Verified" : hasRow ? "Stale" : "Idle";
  stateChip.className = "chip " + (active ? "good" : hasRow ? "warn" : "");

  if (reader.detail) {
    text("tool-detail", reader.detail);
  } else {
    text("tool-detail", "Show the cooking or alchemy tool label in BDO. Reading starts automatically.");
  }

  if (hasRow) {
    const readAt = formatTimestamp(reader.last_read_at);
    text("tool-last", active ? readAt : "Last verified · awaiting refresh");
  } else {
    text("tool-last", "No verified reading yet");
  }
  text("tool-confidence", active ? "two-frame confirmed" : "two-frame check");
  text("scan-count", number(reader.scans));
  text("scan-time", typeof reader.last_seconds === "number"
    ? Math.round(reader.last_seconds * 1000) + " ms"
    : "—");
  text("scan-note", reader.ocr_calls
    ? number(reader.ocr_calls) + " bounded OCR calls"
    : "OCR passes stay bounded");
}

function renderLoot(loot) {
  const body = $("loot-body");
  body.replaceChildren();
  const rows = loot && Array.isArray(loot.recent) ? loot.recent : [];
  const available = Boolean(loot && loot.available);
  text("loot-count", available ? number(loot.count, "0") : "—");
  text("loot-note", available ? "Local profile history" : "No readable local ledger");
  $("loot-empty").hidden = rows.length > 0;
  $("loot-empty").textContent = available
    ? "No loot rows yet. Start a capture to populate the local ledger."
    : "The local ledger is empty or not readable yet.";

  for (const row of rows) {
    const tr = document.createElement("tr");
    const observed = document.createElement("td");
    observed.textContent = formatRecordedAt(row.at);
    const item = document.createElement("td");
    item.textContent = row.item || "Unknown item";
    const quantity = document.createElement("td");
    quantity.className = "right";
    quantity.textContent = number(row.quantity, "—");
    const kind = document.createElement("td");
    const tag = document.createElement("span");
    tag.className = "kind";
    tag.textContent = row.kind || "Drop";
    kind.append(tag);
    tr.append(observed, item, quantity, kind);
    body.append(tr);
  }
}

function renderBridge(state) {
  const bridge = state.bridge || {};
  const healthy = bridge.ok === true;
  const chip = $("engine-chip");
  chip.textContent = healthy ? "Online" : "Unavailable";
  chip.className = "chip " + (healthy ? "good" : "bad");
  text("bridge-version", bridge.bridge_version ? "v" + bridge.bridge_version : "—");
  text("app-version", bridge.app_version || "—");
  text("footer-version", bridge.app_version || "—");
  text("bridge-port", typeof bridge.port === "number" ? String(bridge.port) : "—");
  text("bridge-profile", shortId(bridge.profile_id));
  text("bridge-instance", shortId(bridge.instance_id));
  text("signal-count", number(bridge.signal, "0"));

  const planner = $("planner-link");
  const available = Boolean(state.planner);
  planner.setAttribute("aria-disabled", available ? "false" : "true");
  if (available) {
    planner.setAttribute("href", "/planner");
  } else {
    planner.removeAttribute("href");
  }

  const fairy = $("fairy-link");
  const fairyAvailable = Boolean(state.fairy);
  fairy.setAttribute("aria-disabled", fairyAvailable ? "false" : "true");
  if (fairyAvailable) {
    fairy.setAttribute("href", "/fairy");
  } else {
    fairy.removeAttribute("href");
  }
}

function render(state) {
  renderTool(state);
  renderLoot(state.loot);
  renderBridge(state);
  const stamp = new Date();
  text("footer-updated", "Updated " + stamp.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit"
  }));
}

async function refresh(force = false) {
  if (refreshInFlight || (document.hidden && !force)) {
    return;
  }
  refreshInFlight = true;
  try {
    const response = await fetch("/app-state", {
      cache: "no-store",
      headers: { Accept: "application/json" }
    });
    if (!response.ok) {
      throw new Error("bridge answered " + response.status);
    }
    const state = await response.json();
    render(state);
    hasLoaded = true;
    setConnection("live", "Bridge online · live");
  } catch (error) {
    setConnection("error", hasLoaded ? "Bridge unavailable · retrying" : "Waiting for the local bridge…");
  } finally {
    refreshInFlight = false;
  }
}

refresh(true);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) {
    refresh(true);
  }
});
window.setInterval(() => refresh(), 1000);
