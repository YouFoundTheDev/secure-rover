const state = {
  mode: "MANUAL",
  fault: "NONE",
  throttle: 0,
  steering: 0,
  loss: 0,
  delay: 0,
  sequence: 0,
  threat: 0,
  roverState: "READY",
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
  events: [],
};

const els = {
  state: document.querySelector("#state"),
  mode: document.querySelector("#mode"),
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
    setActive("[data-mode]", button);
    await postForm("/api/command", {
      mode: state.mode,
      throttle: state.throttle,
      steering: state.steering,
    });
  });
});

document.querySelectorAll("[data-fault]").forEach((button) => {
  button.addEventListener("click", async () => {
    state.fault = button.dataset.fault;
    setActive("[data-fault]", button);
    await sendFault();
  });
});

document.querySelectorAll("[data-drive]").forEach((button) => {
  button.addEventListener("click", () => {
    sendDrive(button.dataset.drive);
  });
});

els.loss.addEventListener("input", () => {
  state.loss = Number(els.loss.value);
  sendFault();
});

els.delay.addEventListener("input", () => {
  state.delay = Number(els.delay.value);
  sendFault();
});

document.querySelector("#estop").addEventListener("click", async () => {
  await postForm("/api/estop", {});
  await refresh();
});

document.querySelector("#reset").addEventListener("click", async () => {
  state.throttle = 0;
  state.steering = 0;
  await postForm("/api/reset", {});
  await refresh();
});

function setActive(selector, active) {
  document.querySelectorAll(selector).forEach((button) => {
    button.classList.toggle("active", button === active);
  });
}

async function sendDrive(direction) {
  const vectors = {
    forward: [600, 0],
    back: [-450, 0],
    left: [240, -500],
    right: [240, 500],
    stop: [0, 0],
  };

  const [throttle, steering] = vectors[direction] ?? [0, 0];
  state.throttle = throttle;
  state.steering = steering;

  await postForm("/api/command", {
    mode: state.mode,
    throttle,
    steering,
  });
  await refresh();
}

async function sendFault() {
  await postForm("/api/fault", {
    mode: state.fault,
    loss: state.loss,
    delay: state.delay,
  });
}

async function postForm(path, fields) {
  const body = new URLSearchParams(fields);
  const response = await fetch(path, {
    method: "POST",
    headers: {
      "Content-Type": "application/x-www-form-urlencoded",
    },
    body,
  });

  if (!response.ok) {
    throw new Error(`${path} failed: ${response.status}`);
  }
}

async function refresh() {
  try {
    const response = await fetch("/api/telemetry", { cache: "no-store" });
    if (!response.ok) {
      throw new Error(`telemetry failed: ${response.status}`);
    }

    const telemetry = await response.json();
    state.roverState = telemetry.state;
    state.mode = telemetry.mode === "HOLD" ? state.mode : telemetry.mode;
    state.threat = Number(telemetry.threat ?? 0);
    state.frontDistance = Number(telemetry.frontDistanceCm ?? 0);
    state.frontStatus = telemetry.frontStatus ?? frontStatusFromDistance(state.frontDistance);
    state.radarAngle = telemetry.radarAngleDeg;
    state.radarDistance = telemetry.radarDistanceCm;
    state.autonomyAction = telemetry.autonomyAction ?? "HOLD";
    state.safetyNote = telemetry.safetyNote ?? "";
    state.criticalThreshold = Number(telemetry.criticalThresholdCm ?? state.criticalThreshold);
    state.stopThreshold = Number(telemetry.stopThresholdCm ?? state.stopThreshold);
    state.clearThreshold = Number(telemetry.clearThresholdCm ?? state.clearThreshold);
    state.batteryMv = telemetry.batteryMv;
    state.sequence = telemetry.lastSequence;
    state.motorLeft = telemetry.motorLeft;
    state.motorRight = telemetry.motorRight;
    state.events = telemetry.events ?? [];
    state.fault = telemetry.fault;
    state.loss = telemetry.lossPercent;
    state.delay = telemetry.delayMs;
    els.link.textContent = "connected";
    els.channel.textContent = location.protocol === "https:" ? "TLS" : "HTTP";
    els.tlsState.textContent = location.protocol === "https:" ? "secure" : "local";
    render();
  } catch (error) {
    els.link.textContent = "offline";
    console.error(error);
  }
}

function render() {
  const threat = Math.max(0, Math.min(100, Number(state.threat) || 0));
  const visual = threatVisual(threat);

  els.state.textContent = state.roverState.replace("_", " ");
  els.mode.textContent = state.mode;
  els.sequence.textContent = String(state.sequence);
  els.threatFill.style.width = `${threat}%`;
  els.threatFill.style.background = visual.fill;
  els.threatFill.style.boxShadow = visual.glow;
  els.threatValue.textContent = `${threat}%`;
  els.threatBadge.textContent = visual.label;
  els.threatBadge.style.borderColor = visual.badgeBorder;
  els.threatBadge.style.background = visual.badgeBg;
  els.threatBadge.style.color = visual.badgeText;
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
  els.lossValue.textContent = `${state.loss}%`;
  els.delayValue.textContent = `${state.delay} ms`;

  document.body.classList.toggle("safe", state.roverState === "SAFE_MODE");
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
  els.loss.value = state.loss;
  els.delay.value = state.delay;

  renderEvents();
  drawRadar();
}

function threatLabel(value) {
  if (value >= 70) {
    return "Critical";
  }
  if (value >= 30) {
    return "Elevated";
  }
  return "Nominal";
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
  ctx.strokeStyle = beamColor;
  ctx.lineWidth = 3;
  ctx.strokeStyle = beamGradient;
  ctx.beginPath();
  ctx.moveTo(originX, originY);
  ctx.lineTo(originX + Math.cos(beam) * radius, originY + Math.sin(beam) * radius);
  ctx.stroke();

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

setInterval(refresh, 300);
refresh();
