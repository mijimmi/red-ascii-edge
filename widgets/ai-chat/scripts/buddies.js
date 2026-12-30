"use strict";
// Three pixel characters, drawn from the short maps below. No images and no timer of their own: widget.js calls
// tickBuddies() from the loop that already moves the background, and a character is redrawn only when its pose changes.
//   # body   + light   o hole (eyes, mouth)
const BUDDY = {
  claude: {
    color: "#ff8a66", light: "#ffd9cc",
    body: [
      "...............",
      "...............",
      "...............",
      ".....#####.....",
      "....#######....",
      "...#########...",
      "...#########...",
      "...#########...",
      "...#########...",
      "....#######....",
      ".....#####.....",
    ],
    // The rays of its spark. Swapping them makes it twinkle; swapping fast makes it look busy.
    rays: [
      [[7, 0], [7, 1], [7, 2], [2, 1], [3, 2], [12, 1], [11, 2], [0, 6], [1, 6], [2, 6], [12, 6], [13, 6], [14, 6], [2, 11], [3, 10], [12, 11], [11, 10]],
      [[7, 1], [7, 2], [4, 1], [4, 2], [10, 1], [10, 2], [1, 4], [2, 5], [13, 4], [12, 5], [1, 8], [2, 8], [13, 8], [12, 8], [3, 10], [11, 10]],
    ],
    legs: [[[6, 11], [6, 12], [8, 11], [8, 12]], [[5, 11], [5, 12], [9, 11], [9, 12]]],
    eyes: 6, mouth: 8,
  },
  agy: {
    color: "#ff4a3d", light: "#ffd9cc",
    body: [
      "...............",
      "...............",
      "...............",
      ".....#####.....",
      "....#######....",
      "...#########...",
      "...#########...",
      "...#########...",
      "...####.####...",
      "..####...####..",
      ".####.....####.",
      "####.......####",
    ],
    eyes: 5, mouth: 7, dot: true,
  },
  // Regular Claude chats: a speech bubble.
  desk: {
    color: "#c9a2ff", light: "#f0e4ff",
    body: [
      "...............",
      "...............",
      ".#############.",
      "###############",
      "###############",
      "###############",
      "###############",
      "###############",
      "###############",
      ".#############.",
      "...####........",
      "...###.........",
      "...#...........",
    ],
    eyes: 5, mouth: 8,
  },
};
const GRID = 17; // cells across and down, with a margin for hops and hovering

// Which pose belongs to tick t (about 6 a second). Returns only what changes, so equal poses can be skipped.
function buddyPose(app, state, t) {
  const slow = Math.floor(t / 4), pose = { eyes: "open", mouth: "", rays: 0, legs: 0, y: 1, dot: 0, extra: "" };
  if (t % 26 === 0) pose.eyes = "shut"; // blink
  if (app === "claude") pose.rays = slow % 6 === 0 ? 1 : 0;
  else { pose.y = [0, 0, 1, 1][slow % 4]; pose.dot = [0, 0, 0, 1][slow % 4]; }
  if (state === "sleep") return { ...pose, eyes: "shut", rays: 0, y: app === "agy" ? 2 : 1, dot: 1, extra: "z" + Math.floor(t / 6) % 3 };
  if (state === "work") return { ...pose, eyes: ["left", "left", "up", "right", "right", "up"][Math.floor(t / 3) % 6], rays: t % 2, dot: "orbit" + t % 6 };
  if (state === "runright" || state === "runleft") return { ...pose, eyes: state.slice(3), rays: Math.floor(t / 2) % 2, legs: t % 2, y: app === "claude" ? 1 - t % 2 : pose.y + 1, dot: t % 2 };
  if (state === "talk") return { ...pose, mouth: ["", "small", "open", "small"][t % 4], legs: slow % 2 };
  if (state === "listen") return { ...pose, eyes: "wide", y: 1, extra: "ear" + Math.floor(t / 2) % 3 };
  if (state === "happy") return { ...pose, eyes: "smile", mouth: "open", y: [1, 0, -1, 0][t % 4], legs: t % 2, rays: t % 2 };
  return pose;
}

function drawBuddy(canvas, state, t) {
  const app = canvas.dataset.buddy, pose = buddyPose(app, state, t), key = JSON.stringify(pose);
  if (canvas.pose === key) return false;
  canvas.pose = key;
  const b = BUDDY[app], c = canvas.width / GRID, g = canvas.getContext("2d");
  const hole = "#050101", cells = new Map(), put = (x, y, color) => cells.set(x + "," + y, [x, y, color]);
  b.body.forEach((row, y) => [...row].forEach((ch, x) => { if (ch === "#") put(x, y, b.color); }));
  if (b.rays) for (const [x, y] of [...b.rays[pose.rays], ...b.legs[pose.legs]]) put(x, y, b.color);
  else if (b.dot) {
    // The dot above the arch: bobs on its own, or circles while working.
    const [dx, dy] = String(pose.dot).startsWith("orbit") ? [[-5, 2], [-3, 0], [0, 0], [3, 0], [5, 2], [0, 0]][pose.dot.slice(5)] : [0, pose.dot];
    for (const x of [6, 7, 8]) for (const y of [0, 1]) put(x + dx, y + dy, b.light);
  }
  const e = b.eyes;
  for (const x of [5, 9]) {
    if (pose.eyes === "shut") { put(x, e + 1, hole); put(x + (x < 7 ? -1 : 1), e + 1, hole); }
    else if (pose.eyes === "smile") { put(x, e - 1, hole); put(x - 1, e, hole); put(x + 1, e, hole); }
    else {
      const [mx, my] = { left: [-1, 0], right: [1, 0], up: [0, -1] }[pose.eyes] || [0, 0];
      put(x + mx, e + my, hole); put(x + mx, e + 1 + my, hole);
      if (pose.eyes === "wide") put(x, e - 1, hole);
    }
  }
  if (pose.mouth) put(7, b.mouth, hole);
  if (pose.mouth === "open") { put(6, b.mouth, hole); put(8, b.mouth, hole); }

  g.clearRect(0, 0, canvas.width, canvas.height);
  const all = [...cells.values()].map(([x, y, color]) => [x + 1, y + 1 + pose.y, color]);
  g.fillStyle = hole; // a dark edge keeps it clear of the background characters
  for (const [x, y] of all) g.fillRect((x - 1) * c, (y - 1) * c, c * 3, c * 3);
  for (const [x, y, color] of all) { g.fillStyle = color; g.fillRect(x * c, y * c, c, c); }
  g.fillStyle = b.light;
  if (pose.extra[0] === "z") { // a small z drifting up
    const y = 2 - pose.extra[1];
    g.clearRect(12 * c, 0, 5 * c, (y + 5) * c);
    g.fillStyle = hole; g.fillRect(12 * c, (y - 1) * c, 5 * c, 6 * c);
    g.fillStyle = b.light;
    for (const [i, j] of [[0, 0], [1, 0], [2, 0], [3, 0], [2, 1], [1, 2], [0, 3], [1, 3], [2, 3], [3, 3]]) g.fillRect((13 + i) * c, (y + j) * c, c, c);
  }
  if (pose.extra.startsWith("ear")) for (let i = 0; i <= +pose.extra[3]; i++) { // sound reaching it
    g.fillRect(0, (6 + i) * c, c, c); g.fillRect((GRID - 1) * c, (6 + i) * c, c, c);
  }
  return true;
}

let buddyTick = 0;
// stateOf(app) says what each one is doing. Characters that aren't on screen are skipped.
function tickBuddies(stateOf, moving) {
  if (moving) buddyTick++;
  for (const c of document.querySelectorAll("canvas[data-buddy]")) if (c.offsetParent) drawBuddy(c, stateOf(c.dataset.buddy), moving ? buddyTick : 1);
}
