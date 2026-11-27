const CONFIG = window.__SECURE_ROVER_CONFIG__ ?? {
  apiBase: "/api",
  apiToken: "",
  secureTransport: location.protocol === "https:",
  channelLabel: location.protocol === "https:" ? "HTTPS/TLS" : "HTTP DEV",
  pollingMs: 300,
};

const state = {
  mode: "MANUAL",
  fault: "NONE",
  throttle: 0,
  steering: 0,
  activeDrive: "stop",
  armed: false,
  estop: false,
  loss: 0,
  delay: 0,
  sequence: 0,
  threat: 0,
  roverState: "READY",
  linkStatus: "NO_SESSION",
  statusCode: "IDLE",
  frontDistance: 0,
  frontStatus: "CLEAR",
  radarAngle: 0,
  radarDistance: 0,
  autonomyAction: "HOLD",
  safetyNote: "Path clear",
  criticalThreshold: 14,
  stopThreshold: 24,
  clearThreshold: 38,
  batteryMv: 0,
  motorLeft: 0,
  motorRight: 0,
  recoveryActive: false,
  safeModeActive: false,
  events: [],
  radarHistory: [],
};

let driveRepeatTimer = null;
let activeDriveButton = null;

const els = {
  state: document.querySelector("#state"),
  mode: document.querySelector("#mode"),
  linkSummary: document.querySelector("#linkSummary"),
  sequence: document.querySelector("#sequence"),
  threatFill: document.querySelector("#threatFill"),
  threatValue: document.querySelector("#threatValue"),
  threatBadge: document.querySelector("#threatBadge"),
  channel: document.querySelector("#channel"),
  frontDistance: document.querySelector("#frontDistance"),
  frontStatus: document.querySelector("#frontStatus"),
  radarSample: document.querySelector("#radarSample"),
  safetyAction: document.querySelector("#safetyAction"),
  safetyNote: document.querySelector("#safetyNote"),
  radarAngleReadout: document.querySelector("#radarAngleReadout"),
  radarDistanceReadout: document.querySelector("#radarDistanceReadout"),
  battery: document.querySelector("#battery"),
  motors: document.querySelector("#motors"),
  link: document.querySelector("#link"),
  tlsState: document.querySelector("#tlsState"),
  attackProfile: document.querySelector("#attackProfile"),
  stationArm: document.querySelector("#stationArm"),
  statusCode: document.querySelector("#statusCode"),
  recoveryState: document.querySelector("#recoveryState"),
  stationState: document.querySelector("#stationState"),
  estopState: document.querySelector("#estopState"),
  enable: document.querySelector("#enable"),
  events: document.querySelector("#events"),
  radar: document.querySelector("#radar"),
  loss: document.querySelector("#loss"),
  delay: document.querySelector("#delay"),
  lossValue: document.querySelector("#lossValue"),
  delayValue: document.querySelector("#delayValue"),
};

document.querySelectorAll("[data-mode]").forEach((button) => {
  button.addEventListener("click", async () => {
    state.mode = button.dataset.mode;
    await sendCommandSnapshot();
  });
});

document.querySelectorAll("[data-fault]").forEach((button) => {
  button.addEventListener("click", async () => {
    state.fault = button.dataset.fault;
    await sendFault();
  });
});

document.querySelectorAll("[data-drive]").forEach((button) => {
  const direction = button.dataset.drive;
  if (direction === "stop") {
    button.addEventListener("click", () => {
      void stopDrive();
    });
    return;
  }

  button.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    button.setPointerCapture?.(event.pointerId);
    void beginDrive(direction, button);
  });

  const stop = (event) => {
    event?.preventDefault?.();
    void stopDrive();
  };

  button.addEventListener("pointerup", stop);
  button.addEventListener("pointercancel", stop);
  button.addEventListener("pointerleave", stop);
  button.addEventListener("lostpointercapture", stop);
});

window.addEventListener("blur", () => {
  if (state.throttle !== 0 || state.steering !== 0) {
    void stopDrive();
  }
});

window.addEventListener("pointerup", () => {
  if (state.activeDrive !== "stop") {
    void stopDrive();
  }
});

els.enable.addEventListener("click", async () => {
  state.armed = !state.armed;
  await sendCommandSnapshot();
});

els.loss.addEventListener("input", () => {
  state.loss = Number(els.loss.value);
  els.lossValue.textContent = `${state.loss}%`;
  void sendFault();
});

els.delay.addEventListener("input", () => {
  state.delay = Number(els.delay.value);
  els.delayValue.textContent = `${state.delay} ms`;
  void sendFault();
});

document.querySelector("#estop").addEventListener("click", async () => {
  await postForm("/estop", {});
  await refresh();
});

document.querySelector("#reset").addEventListener("click", async () => {
  state.throttle = 0;
  state.steering = 0;
  await postForm("/reset", {});
  await refresh();
});

function applyDriveVector(direction) {
  const vectors = {
    forward: [720, 0],
    back: [-520, 0],
    left: [320, -680],
    right: [320, 680],
    stop: [0, 0],
  };

  const [throttle, steering] = vectors[direction] ?? [0, 0];
  state.activeDrive = direction;
  state.throttle = throttle;
  state.steering = steering;
}

function setDriveButton(button) {
  if (activeDriveButton && activeDriveButton !== button) {
    activeDriveButton.classList.remove("active-drive");
  }
  activeDriveButton = button ?? null;
  activeDriveButton?.classList.add("active-drive");
}

function clearDriveButton() {
  activeDriveButton?.classList.remove("active-drive");
  activeDriveButton = null;
}

function clearDriveRepeat() {
  if (driveRepeatTimer !== null) {
    window.clearInterval(driveRepeatTimer);
    driveRepeatTimer = null;
  }
}

async function beginDrive(direction, button) {
  clearDriveRepeat();
  state.mode = "MANUAL";
  applyDriveVector(direction);
  setDriveButton(button);
  await sendCommandSnapshot();

  driveRepeatTimer = window.setInterval(() => {
    void sendCommandSnapshot();
  }, 120);
}

async function stopDrive() {
  clearDriveRepeat();
  clearDriveButton();
  applyDriveVector("stop");
  await sendCommandSnapshot();
}

async function sendCommandSnapshot() {
  await postForm("/command", {
    mode: state.mode,
    throttle: state.throttle,
    steering: state.steering,
    arm: state.armed ? "1" : "0",
  });
  render();
}

async function sendFault() {
  await postForm("/fault", {
    mode: state.fault,
    loss: state.loss,
    delay: state.delay,
  });
}

async function postForm(path, fields) {
  const body = new URLSearchParams(fields);
  const response = await fetch(`${CONFIG.apiBase}${path}`, {
    method: "POST",
    headers: apiHeaders({
      "Content-Type": "application/x-www-form-urlencoded",
    }),
    cache: "no-store",
    body,
  });

  if (!response.ok) {
    throw new Error(`${path} failed: ${response.status}`);
  }
}

function apiHeaders(extra = {}) {
  const headers = { ...extra };
  if (CONFIG.apiToken) {
    headers.Authorization = `Bearer ${CONFIG.apiToken}`;
  }
  return headers;
}

async function refresh() {
  try {
    const response = await fetch(`${CONFIG.apiBase}/telemetry`, {
      cache: "no-store",
      headers: apiHeaders(),
    });

    if (!response.ok) {
      throw new Error(`telemetry failed: ${response.status}`);
    }

    const telemetry = await response.json();
    state.roverState = telemetry.state ?? state.roverState;
    state.mode = telemetry.mode ?? state.mode;
    state.armed = Boolean(telemetry.armed);
    state.estop = Boolean(telemetry.estop);
    state.linkStatus = telemetry.linkStatus ?? "NO_SESSION";
    state.statusCode = telemetry.statusCode ?? "IDLE";
    state.threat = Number(telemetry.threat ?? 0);
    state.frontDistance = Number(telemetry.frontDistanceCm ?? 0);
    state.frontStatus = telemetry.frontStatus ?? frontStatusFromDistance(state.frontDistance);
    state.radarAngle = Number(telemetry.radarAngleDeg ?? 0);
    state.radarDistance = Number(telemetry.radarDistanceCm ?? 0);
    state.autonomyAction = telemetry.autonomyAction ?? "HOLD";
    state.safetyNote = telemetry.safetyNote ?? "";
    state.criticalThreshold = Number(telemetry.criticalThresholdCm ?? state.criticalThreshold);
    state.stopThreshold = Number(telemetry.stopThresholdCm ?? state.stopThreshold);
    state.clearThreshold = Number(telemetry.clearThresholdCm ?? state.clearThreshold);
    state.batteryMv = Number(telemetry.batteryMv ?? 0);
    state.sequence = Number(telemetry.lastSequence ?? 0);
    state.motorLeft = Number(telemetry.motorLeft ?? 0);
    state.motorRight = Number(telemetry.motorRight ?? 0);
    state.events = telemetry.events ?? [];
    state.fault = telemetry.fault ?? state.fault;
    state.loss = Number(telemetry.lossPercent ?? state.loss ?? 0);
    state.delay = Number(telemetry.delayMs ?? state.delay ?? 0);
    state.safeModeActive = Boolean(telemetry.safeModeActive);
    state.recoveryActive = Boolean(telemetry.recoveryActive);
    pushRadarSample(state.radarAngle, state.radarDistance);
    render();
  } catch (error) {
    state.linkStatus = "DASHBOARD_LOST";
    els.linkSummary.textContent = "DASHBOARD LOST";
    els.link.textContent = "DASHBOARD_LOST";
    console.error(error);
  }
}

function pushRadarSample(angle, distance) {
  if (!Number.isFinite(angle) || !Number.isFinite(distance) || distance <= 0) {
    return;
  }

  const last = state.radarHistory.at(-1);
  if (last && last.angle === angle && last.distance === distance) {
    return;
  }

  state.radarHistory.push({ angle, distance });
  if (state.radarHistory.length > 28) {
    state.radarHistory.shift();
  }
}

function render() {
  const threat = Math.max(0, Math.min(100, Number(state.threat) || 0));
  const visual = threatVisual(threat);

  els.state.textContent = state.roverState.replaceAll("_", " ");
  els.mode.textContent = state.mode;
  els.linkSummary.textContent = formatToken(state.linkStatus);
  els.sequence.textContent = String(state.sequence);
  els.channel.textContent = CONFIG.channelLabel;
  els.threatFill.style.width = `${threat}%`;
  els.threatFill.style.background = visual.fill;
  els.threatFill.style.boxShadow = visual.glow;
  els.threatValue.textContent = `${threat}%`;
  els.threatBadge.textContent = visual.label;
  els.threatBadge.style.borderColor = visual.badgeBorder;
  els.threatBadge.style.background = visual.badgeBg;
  els.threatBadge.style.color = visual.badgeText;

  els.stationState.textContent = state.armed ? "ARMED" : "DISARMED";
  els.estopState.textContent = state.estop ? "LATCHED" : "CLEAR";
  els.enable.textContent = state.armed ? "Disarm link" : "Arm link";
  els.enable.classList.toggle("active", state.armed);

  els.stationArm.textContent = state.armed ? "armed" : "disarmed";
  els.attackProfile.textContent = state.fault;
  els.link.textContent = state.linkStatus;
  els.statusCode.textContent = formatToken(state.statusCode);
  els.frontDistance.textContent = `${state.frontDistance} cm`;
  els.frontStatus.textContent = formatToken(state.frontStatus);
  els.frontStatus.className = statusClass(state.frontStatus);
  els.radarSample.textContent = `${state.radarAngle} deg / ${state.radarDistance} cm`;
  els.safetyAction.textContent = formatToken(state.autonomyAction);
  els.safetyAction.className = actionClass(state.autonomyAction);
  els.safetyNote.textContent = state.safetyNote || "Path clear";
  els.radarAngleReadout.textContent = `${state.radarAngle} deg`;
  els.radarDistanceReadout.textContent = `${state.radarDistance} cm`;
  els.battery.textContent = `${(state.batteryMv / 1000).toFixed(2)} V`;
  els.motors.textContent = `${state.motorLeft} / ${state.motorRight}`;
  els.recoveryState.textContent = state.safeModeActive
    ? "safe"
    : state.recoveryActive
      ? "recovery"
      : "idle";
  els.tlsState.textContent = CONFIG.secureTransport ? "AUTH HTTPS" : "HTTP DEV";
  els.lossValue.textContent = `${state.loss}%`;
  els.delayValue.textContent = `${state.delay} ms`;

  document.body.classList.toggle("safe", state.roverState === "SAFE_MODE" || state.safeModeActive);
  document.body.classList.toggle("attack", state.roverState === "UNDER_ATTACK");
  document.body.classList.toggle(
    "front-blocked",
    ["CRITICAL", "BLOCKED"].includes(state.frontStatus),
  );
  document.body.classList.toggle("front-near", state.frontStatus === "NEAR");
  document.body.classList.toggle("threat-elevated", threat >= 30 && threat < 70);
  document.body.classList.toggle("threat-critical", threat >= 70);

  document.querySelectorAll("[data-fault]").forEach((button) => {
    button.classList.toggle("active", button.dataset.fault === state.fault);
  });
  document.querySelectorAll("[data-mode]").forEach((button) => {
    button.classList.toggle("active", button.dataset.mode === state.mode);
  });
  document.querySelectorAll("[data-drive]").forEach((button) => {
    button.classList.toggle("active-drive", button.dataset.drive === state.activeDrive && state.activeDrive !== "stop");
  });

  els.loss.value = String(state.loss);
  els.delay.value = String(state.delay);

  renderEvents();
  drawRadar();
}

function frontStatusFromDistance(distance) {
  if (!distance) {
    return "NO_ECHO";
  }
  if (distance <= state.criticalThreshold) {
    return "CRITICAL";
  }
  if (distance < state.stopThreshold) {
    return "BLOCKED";
  }
  if (distance < state.clearThreshold) {
    return "NEAR";
  }
  return "CLEAR";
}

function formatToken(value) {
  return String(value ?? "")
    .replaceAll("_", " ")
    .toLowerCase()
    .replace(/\b[a-z]/g, (letter) => letter.toUpperCase());
}

function statusClass(status) {
  const normalized = String(status ?? "").toLowerCase();
  return `status-value status-${normalized.replaceAll("_", "-")}`;
}

function actionClass(action) {
  const normalized = String(action ?? "").toLowerCase();
  return `status-value action-${normalized.replaceAll("_", "-")}`;
}

function threatVisual(value) {
  if (value >= 70) {
    return {
      label: "Critical",
      fill: "linear-gradient(90deg, #ff9466, #ff5d66)",
      glow: "0 0 18px rgba(255, 93, 102, 0.34)",
      badgeBorder: "rgba(255, 93, 102, 0.4)",
      badgeBg: "rgba(255, 93, 102, 0.12)",
      badgeText: "#ffd8db",
    };
  }

  if (value >= 30) {
    return {
      label: "Elevated",
      fill: "linear-gradient(90deg, #d6cb47, #f0a94c)",
      glow: "0 0 18px rgba(241, 200, 75, 0.3)",
      badgeBorder: "rgba(241, 200, 75, 0.4)",
      badgeBg: "rgba(241, 200, 75, 0.12)",
      badgeText: "#fff1bf",
    };
  }

  return {
    label: "Nominal",
    fill: "linear-gradient(90deg, #47d68a, #79e76d)",
    glow: "0 0 18px rgba(71, 214, 138, 0.3)",
    badgeBorder: "rgba(71, 214, 138, 0.32)",
    badgeBg: "rgba(71, 214, 138, 0.1)",
    badgeText: "#dff9ea",
  };
}

function renderEvents() {
  els.events.replaceChildren();

  for (const event of state.events.slice(0, 40)) {
    const item = document.createElement("li");
    item.textContent = event;
    els.events.append(item);
  }
}

function drawRadar() {
  const canvas = els.radar;
  const ctx = canvas.getContext("2d");
  const rect = canvas.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  const targetWidth = Math.max(320, Math.floor(rect.width * dpr));
  const targetHeight = Math.max(320, Math.floor(rect.height * dpr));

  if (canvas.width !== targetWidth || canvas.height !== targetHeight) {
    canvas.width = targetWidth;
    canvas.height = targetHeight;
  }

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

  const width = canvas.width / dpr;
  const height = canvas.height / dpr;
  const originX = width / 2;
  const originY = height - 18;
  const maxRangeCm = 180;
  const radius = Math.min(width * 0.47, height * 0.9);

  ctx.clearRect(0, 0, width, height);
  const gradient = ctx.createRadialGradient(originX, originY, 0, originX, originY, radius);
  gradient.addColorStop(0, "#0e1d19");
  gradient.addColorStop(1, "#07100f");
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, width, height);

  ctx.strokeStyle = "#34504a";
  ctx.lineWidth = 1;
  for (let ring = 0.25; ring <= 1; ring += 0.25) {
    ctx.beginPath();
    ctx.arc(originX, originY, radius * ring, Math.PI, 0);
    ctx.stroke();

    ctx.fillStyle = "#6f8880";
    ctx.font = "11px system-ui";
    ctx.fillText(`${Math.round(ring * maxRangeCm)} cm`, originX + 8, originY - radius * ring - 5);
  }

  for (let angle = -90; angle <= 90; angle += 30) {
    const rad = ((angle - 90) * Math.PI) / 180;
    ctx.beginPath();
    ctx.moveTo(originX, originY);
    ctx.lineTo(originX + Math.cos(rad) * radius, originY + Math.sin(rad) * radius);
    ctx.stroke();
  }

  for (let index = 0; index < state.radarHistory.length; index += 1) {
    const sample = state.radarHistory[index];
    const beam = ((sample.angle - 90) * Math.PI) / 180;
    const sampleRadius = radius * Math.min(1, sample.distance / maxRangeCm);
    const alpha = (index + 1) / state.radarHistory.length;
    ctx.fillStyle = `rgba(122, 167, 255, ${0.08 + alpha * 0.22})`;
    ctx.beginPath();
    ctx.arc(
      originX + Math.cos(beam) * sampleRadius,
      originY + Math.sin(beam) * sampleRadius,
      3,
      0,
      Math.PI * 2,
    );
    ctx.fill();
  }

  const beam = ((state.radarAngle - 90) * Math.PI) / 180;
  const beamGradient = ctx.createLinearGradient(
    originX,
    originY,
    originX + Math.cos(beam) * radius,
    originY + Math.sin(beam) * radius,
  );
  beamGradient.addColorStop(0, "rgba(255,255,255,0.1)");
  const beamColor = radarBeamColor();
  beamGradient.addColorStop(1, beamColor);
  ctx.lineWidth = 3;
  ctx.strokeStyle = beamGradient;
  ctx.beginPath();
  ctx.moveTo(originX, originY);
  ctx.lineTo(originX + Math.cos(beam) * radius, originY + Math.sin(beam) * radius);
  ctx.stroke();

  if (state.radarDistance > 0) {
    const targetRadius = radius * Math.min(1, state.radarDistance / maxRangeCm);
    ctx.shadowColor = "#f2c94c";
    ctx.shadowBlur = 12;
    ctx.fillStyle = "#f2c94c";
    ctx.beginPath();
    ctx.arc(
      originX + Math.cos(beam) * targetRadius,
      originY + Math.sin(beam) * targetRadius,
      5,
      0,
      Math.PI * 2,
    );
    ctx.fill();
    ctx.shadowBlur = 0;
  }

  ctx.fillStyle = "#9fb0ac";
  ctx.font = "12px system-ui";
  ctx.fillText(`${state.radarAngle} deg`, 14, 22);
  ctx.fillText(`${state.radarDistance} cm`, 14, 40);
  ctx.fillText(formatToken(state.frontStatus), 14, 58);
}

function radarBeamColor() {
  if (["CRITICAL", "BLOCKED"].includes(state.frontStatus) || state.threat >= 70) {
    return "#ff5d66";
  }
  if (state.frontStatus === "NEAR" || state.threat >= 30) {
    return "#f1c84b";
  }
  return "#55d688";
}

setInterval(() => {
  void refresh();
}, CONFIG.pollingMs);

render();
void refresh();
