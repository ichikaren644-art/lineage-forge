import init, { analyze, blast_radius_query } from './pkg/lineage_engine.js';

const state = {
  files: [], // {name, content, kind}
  analysis: null,
  selectedNodeId: null,
  hoveredNodeId: null,
  transform: { x: 40, y: 40, k: 1 },
  isPanning: false,
  panStart: null,
  nodeLayout: new Map(), // id -> {x,y,w,h,stage}
  edgeLayout: [],
  wasmReady: false,
  filesExpanded: false,
  inspectorSheetOpen: false,
};

const $ = (id) => document.getElementById(id);
const canvas = $('dag-canvas');
const ctx = canvas.getContext('2d');
const wrap = $('canvas-wrap');

function setEngineStatus(kind, text) {
  const dot = $('engine-dot');
  const label = $('engine-status-text');
  dot.className = 'pill-dot ' + (kind || '');
  // Step 4: show a compact status ("Ready" when wasm is up).
  if (kind === 'ok') {
    label.textContent = 'Ready';
    $('engine-status').title = text || 'Engine ready';
  } else if (kind === 'err') {
    label.textContent = 'Error';
    $('engine-status').title = text || 'Engine error';
  } else {
    label.textContent = 'Loading…';
    $('engine-status').title = text || 'Loading engine';
  }
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}

function fileKind(name) {
  const n = name.toLowerCase();
  if (n.endsWith('.sql')) return 'sql';
  if (n.endsWith('.csv')) return 'csv';
  return 'txt';
}

function formatBytes(n) {
  if (n < 1024) return n + ' B';
  if (n < 1024 * 1024) return (n / 1024).toFixed(1) + ' KB';
  return (n / (1024*1024)).toFixed(1) + ' MB';
}

function nodeColor(kind) {
  switch (kind) {
    case 'csv': return { fill: '#152a22', stroke: '#3d8b6e', text: '#bff2da' };
    case 'view': return { fill: '#152233', stroke: '#4a86b8', text: '#cfe8ff' };
    case 'table': return { fill: '#1f2233', stroke: '#7a7fd1', text: '#dfe1ff' };
    case 'cte': return { fill: '#25202e', stroke: '#8a6bb0', text: '#eadcff' };
    case 'dashboard': return { fill: '#2a2216', stroke: '#c79a4a', text: '#ffe7b0' };
    default: return { fill: '#1c2128', stroke: '#6a7a8a', text: '#d8e2ec' };
  }
}

function kindLabel(kind) {
  return (kind || 'unknown').toUpperCase();
}

async function boot() {
  setEngineStatus('', 'Loading engine…');
  const errors = [];
  // Strategy 1: default init (uses import.meta.url)
  try {
    await init();
    state.wasmReady = true;
    setEngineStatus('ok', 'Engine ready (Wasm)');
    console.log('[lineageforge] wasm ready (default init)');
    return;
  } catch (e1) {
    const msg = (e1 && (e1.stack || e1.message)) ? (e1.stack || e1.message) : String(e1);
    console.warn('Default wasm init failed, trying fallback:', e1);
    errors.push('default: ' + msg);
  }
  // Strategy 2: fetch bytes manually then init
  try {
    const url = new URL('./pkg/lineage_engine_bg.wasm', window.location.href);
    const resp = await fetch(url);
    if (!resp.ok) throw new Error(`HTTP ${resp.status} ${resp.statusText} for ${url}`);
    const bytes = await resp.arrayBuffer();
    await init({ module_or_path: bytes });
    state.wasmReady = true;
    setEngineStatus('ok', 'Engine ready (Wasm)');
    console.log('[lineageforge] wasm ready (bytes fallback)');
    return;
  } catch (e2) {
    const msg = (e2 && (e2.stack || e2.message)) ? (e2.stack || e2.message) : String(e2);
    console.warn('Fallback wasm init failed:', e2);
    errors.push('fallback: ' + msg);
  }
  const detail = errors.join(' | ');
  setEngineStatus('err', 'Engine failed to load');
  showFatal('Failed to load the WebAssembly engine. ' + detail);
  setMeta('Engine load error: ' + detail);
}

function showFatal(msg) {
  $('canvas-empty').style.display = 'flex';
  $('canvas-empty').querySelector('.canvas-empty-title').textContent = 'Engine error';
  $('canvas-empty').querySelector('.canvas-empty-sub').textContent = msg;
  const btn = $('btn-sample-2');
  btn.style.display = 'inline-block';
  btn.textContent = 'Retry engine load';
  btn.onclick = async () => { btn.textContent = 'Retrying...'; try { await boot(); if (state.wasmReady) { btn.textContent = 'Load sample warehouse'; btn.onclick = () => loadSampleFiles(); await loadSampleFiles(); } } catch(_){} };
}

function refreshFileList() {
  const list = $('file-list');
  const countEl = $('file-count');
  const toggle = $('files-toggle');
  const caret = $('files-toggle-caret');
  const wrap = $('file-list-wrap');
  list.innerHTML = '';
  const n = state.files.length;
  const label = n === 1 ? '1 file' : `${n} files`;
  if (countEl) countEl.textContent = label;
  if (toggle) {
    toggle.setAttribute('aria-expanded', state.filesExpanded ? 'true' : 'false');
    toggle.title = state.filesExpanded ? 'Hide loaded files' : 'Show loaded files';
  }
  if (caret) caret.textContent = state.filesExpanded ? '▾' : '▸';
  if (wrap) wrap.hidden = !state.filesExpanded;

  if (n === 0) {
    const li = document.createElement('li');
    li.className = 'file-list-empty';
    li.id = 'file-list-empty';
    li.textContent = 'No files loaded yet.';
    list.appendChild(li);
    return;
  }
  for (const f of state.files) {
    const li = document.createElement('li');
    li.className = 'file-item';
    const k = fileKind(f.name);
    li.innerHTML = `
      <div class="file-item-left">
        <span class="file-kind ${k}">${k}</span>
        <span class="file-name" title="${escapeHtml(f.name)}">${escapeHtml(f.name)}</span>
      </div>
      <div style="display:flex;align-items:center;gap:8px;">
        <span class="file-size">${formatBytes(f.content.length)}</span>
        <button class="file-remove" data-remove="${escapeHtml(f.name)}" title="Remove file">×</button>
      </div>`;
    list.appendChild(li);
  }
}

function upsertFiles(newFiles) {
  for (const nf of newFiles) {
    const idx = state.files.findIndex(f => f.name === nf.name);
    if (idx >= 0) state.files[idx] = nf;
    else state.files.push(nf);
  }
  // sort: csv then sql then others, then name
  state.files.sort((a,b) => {
    const ka = fileKind(a.name), kb = fileKind(b.name);
    const oa = ka === 'csv' ? 0 : ka === 'sql' ? 1 : 2;
    const ob = kb === 'csv' ? 0 : kb === 'sql' ? 1 : 2;
    if (oa !== ob) return oa - ob;
    return a.name.localeCompare(b.name);
  });
  refreshFileList();
}

async function readFileAsText(file) {
  return await file.text();
}

async function handleFileInput(fileList) {
  const arr = Array.from(fileList || []);
  const loaded = [];
  for (const file of arr) {
    const name = file.name;
    const k = fileKind(name);
    if (k !== 'sql' && k !== 'csv') continue;
    const content = await readFileAsText(file);
    loaded.push({ name, content, kind: k });
  }
  if (loaded.length === 0) return;
  upsertFiles(loaded);
  await runAnalysis();
}

function removeFile(name) {
  state.files = state.files.filter(f => f.name !== name);
  refreshFileList();
  runAnalysis();
}

function clearWorkspace() {
  state.files = [];
  state.analysis = null;
  state.selectedNodeId = null;
  state.hoveredNodeId = null;
  state.nodeLayout.clear();
  state.edgeLayout = [];
  refreshFileList();
  renderAll();
  setMeta('Workspace cleared.');
}

function setMeta(text) { $('parse-meta').textContent = text; }

async function runAnalysis() {
  if (!state.wasmReady) {
    setMeta('Engine not ready yet.');
    return;
  }
  if (state.files.length === 0) {
    state.analysis = null;
    state.selectedNodeId = null;
    state.nodeLayout.clear();
    state.edgeLayout = [];
    renderAll();
    setMeta('No files loaded.');
    return;
  }
  const t0 = performance.now();
  try {
    const payload = {
      files: state.files.map(f => ({ name: f.name, content: f.content, kind: fileKind(f.name) })),
      jaccard_threshold: 0.2,
    };
    const result = analyze(payload);
    state.analysis = result;
    // Validate selection
    if (state.selectedNodeId && !result.graph.nodes.find(n => n.id === state.selectedNodeId)) {
      state.selectedNodeId = null;
    }
    const t1 = performance.now();
    const ms = (t1 - t0).toFixed(1);
    setMeta(`Analyzed ${state.files.length} file(s) in ${ms} ms. All local.`);
    renderAll();
  } catch (e) {
    console.error('Analysis error', e);
    state.analysis = { error: String(e) };
    setMeta('Analysis failed: ' + (e && e.message ? e.message : String(e)));
    renderAll();
  }
}

function getAnalysis() {
  const a = state.analysis;
  if (!a || a.error) return null;
  return a;
}

function computeLayout(analysis) {
  state.nodeLayout.clear();
  state.edgeLayout = [];
  if (!analysis) return;

  const nodes = analysis.graph.nodes;
  const edges = analysis.graph.edges;
  const stages = analysis.topo.stages || [];
  const nodeById = new Map(nodes.map(n => [n.id, n]));

  // Build stage index
  const stageIndex = new Map();
  stages.forEach((stage, si) => stage.forEach(id => stageIndex.set(id, si)));

  // Place cycle nodes / un-staged nodes in extra stage
  let maxStage = stages.length > 0 ? stages.length - 1 : -1;
  const unplaced = nodes.filter(n => !stageIndex.has(n.id));
  if (unplaced.length > 0) {
    maxStage += 1;
    unplaced.forEach(n => stageIndex.set(n.id, maxStage));
    stages.push(unplaced.map(n => n.id)); // logical only
  }

  // Group by stage
  const byStage = new Map();
  for (const n of nodes) {
    const si = stageIndex.has(n.id) ? stageIndex.get(n.id) : 0;
    if (!byStage.has(si)) byStage.set(si, []);
    byStage.get(si).push(n.id);
  }
  // sort nodes within stage deterministically
  for (const [si, ids] of byStage.entries()) {
    ids.sort();
    byStage.set(si, ids);
  }

  const stageCount = Math.max(1, maxStage + 1);
  const colW = 260;
  const rowH = 84;
  const nodeW = 190;
  const nodeH = 54;
  const padX = 60;
  const padY = 50;

  for (let si = 0; si < stageCount; si++) {
    const ids = byStage.get(si) || [];
    const totalH = ids.length * rowH;
    for (let r = 0; r < ids.length; r++) {
      const id = ids[r];
      const x = padX + si * colW;
      const y = padY + r * rowH;
      state.nodeLayout.set(id, { x, y, w: nodeW, h: nodeH, stage: si });
    }
  }

  // Edge layout
  for (const e of edges) {
    if (state.nodeLayout.has(e.from) && state.nodeLayout.has(e.to)) {
      state.edgeLayout.push({
        from: e.from,
        to: e.to,
        label: e.label || '',
        column_mappings: e.column_mappings || [],
      });
    }
  }

  // Center vertically a bit based on max rows
  let maxRows = 1;
  for (const ids of byStage.values()) maxRows = Math.max(maxRows, ids.length);
  state._layoutMeta = { stageCount, maxRows, colW, rowH, padX, padY, nodeW, nodeH };
}

function resizeCanvas() {
  const dpr = window.devicePixelRatio || 1;
  const rect = wrap.getBoundingClientRect();
  const w = Math.max(300, Math.floor(rect.width));
  const h = Math.max(300, Math.floor(rect.height));
  canvas.width = Math.floor(w * dpr);
  canvas.height = Math.floor(h * dpr);
  canvas.style.width = w + 'px';
  canvas.style.height = h + 'px';
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  draw();
}

function worldToScreen(x, y) {
  return { x: x * state.transform.k + state.transform.x, y: y * state.transform.k + state.transform.y };
}
function screenToWorld(x, y) {
  return { x: (x - state.transform.x) / state.transform.k, y: (y - state.transform.y) / state.transform.k };
}

function clearCanvas() {
  const dpr = window.devicePixelRatio || 1;
  ctx.save();
  ctx.setTransform(1,0,0,1,0,0);
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.restore();
}

function roundRect(ctx, x, y, w, h, r) {
  const rr = Math.min(r, w/2, h/2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

function getCycleNodeSet() {
  const a = getAnalysis();
  if (!a) return new Set();
  const s = new Set();
  for (const comp of (a.scc.cycle_components || [])) for (const id of comp) s.add(id);
  return s;
}

function getCycleEdgeSet() {
  const a = getAnalysis();
  if (!a) return new Set();
  const cycleNodes = getCycleNodeSet();
  const set = new Set();
  for (const e of a.graph.edges) {
    if (cycleNodes.has(e.from) && cycleNodes.has(e.to)) set.add(e.from + '->' + e.to);
  }
  return set;
}

function getBlastSets() {
  const a = getAnalysis();
  const sel = state.selectedNodeId;
  const up = new Set();
  const down = new Set();
  if (!a || !sel) return { up, down };
  // compute from analysis via local BFS on graph for instant feedback
  const edges = a.graph.edges;
  const out = new Map();
  const inc = new Map();
  for (const n of a.graph.nodes) { out.set(n.id, []); inc.set(n.id, []); }
  for (const e of edges) {
    if (!out.has(e.from)) out.set(e.from, []);
    if (!inc.has(e.to)) inc.set(e.to, []);
    out.get(e.from).push(e.to);
    inc.get(e.to).push(e.from);
  }
  // downstream
  const q1 = [sel];
  const seen1 = new Set([sel]);
  while (q1.length) {
    const cur = q1.shift();
    for (const nx of (out.get(cur) || [])) {
      if (!seen1.has(nx)) { seen1.add(nx); down.add(nx); q1.push(nx); }
    }
  }
  // upstream
  const q2 = [sel];
  const seen2 = new Set([sel]);
  while (q2.length) {
    const cur = q2.shift();
    for (const nx of (inc.get(cur) || [])) {
      if (!seen2.has(nx)) { seen2.add(nx); up.add(nx); q2.push(nx); }
    }
  }
  return { up, down };
}

function draw() {
  const a = getAnalysis();
  const dpr = window.devicePixelRatio || 1;
  const W = canvas.width / dpr;
  const H = canvas.height / dpr;
  clearCanvas();

  // background grid
  ctx.save();
  ctx.fillStyle = '#0a0d11';
  ctx.fillRect(0, 0, W, H);
  drawGrid(W, H);
  ctx.restore();

  if (!a) return;

  const { x: tx, y: ty, k } = state.transform;
  ctx.save();
  ctx.translate(tx, ty);
  ctx.scale(k, k);

  const cycleNodes = getCycleNodeSet();
  const cycleEdges = getCycleEdgeSet();
  const blast = getBlastSets();
  const sel = state.selectedNodeId;
  const hover = state.hoveredNodeId;

  // Stage bands
  drawStageBands();

  // Edges
  for (const e of state.edgeLayout) {
    const aN = state.nodeLayout.get(e.from);
    const bN = state.nodeLayout.get(e.to);
    if (!aN || !bN) continue;
    const key = e.from + '->' + e.to;
    const isCycle = cycleEdges.has(key);
    const isUp = sel && (e.to === sel || (blast.up.has(e.to) && blast.up.has(e.from)) || (blast.up.has(e.from) && e.to === sel));
    const isDown = sel && (e.from === sel || (blast.down.has(e.from) && blast.down.has(e.to)) || (blast.down.has(e.to) && e.from === sel));
    const isUpEdge = sel && (blast.up.has(e.from) || e.from === sel) && (blast.up.has(e.to) || e.to === sel) && (blast.up.has(e.to) || e.to === sel) && (incOrUp(a, sel, e));
    // simpler: highlight if both endpoints in upstream set+sel or downstream set+sel
    const inUpPath = sel && ( (e.to === sel && blast.up.has(e.from)) || (blast.up.has(e.to) && blast.up.has(e.from)) );
    const inDownPath = sel && ( (e.from === sel && blast.down.has(e.to)) || (blast.down.has(e.from) && blast.down.has(e.to)) );

    let stroke = '#3a4653';
    let width = 1.2;
    let alpha = 0.85;
    if (isCycle) { stroke = '#ff6b7a'; width = 2; alpha = 1; }
    else if (inDownPath) { stroke = '#ffcc66'; width = 2; alpha = 1; }
    else if (inUpPath) { stroke = '#7cc7ff'; width = 2; alpha = 1; }
    else if (sel) { alpha = 0.18; }

    drawEdge(aN, bN, stroke, width, alpha, isCycle);
  }

  // Nodes
  for (const node of a.graph.nodes) {
    const nl = state.nodeLayout.get(node.id);
    if (!nl) continue;
    const isSel = sel === node.id;
    const isHover = hover === node.id;
    const isCycle = cycleNodes.has(node.id);
    const isUp = blast.up.has(node.id);
    const isDown = blast.down.has(node.id);
    drawNode(node, nl, { isSel, isHover, isCycle, isUp, isDown, dimmed: !!sel && !isSel && !isUp && !isDown });
  }

  ctx.restore();
}

function incOrUp(a, sel, e) {
  // unused helper kept simple
  return true;
}

function drawGrid(W, H) {
  const { x: tx, y: ty, k } = state.transform;
  const size = 32 * k;
  if (size < 8) return;
  const ox = ((tx % size) + size) % size;
  const oy = ((ty % size) + size) % size;
  ctx.save();
  ctx.strokeStyle = '#141a20';
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let x = ox; x < W; x += size) { ctx.moveTo(x + 0.5, 0); ctx.lineTo(x + 0.5, H); }
  for (let y = oy; y < H; y += size) { ctx.moveTo(0, y + 0.5); ctx.lineTo(W, y + 0.5); }
  ctx.stroke();
  ctx.restore();
}

function drawStageBands() {
  const a = getAnalysis();
  if (!a) return;
  const stages = a.topo.stages || [];
  const meta = state._layoutMeta;
  if (!meta) return;
  const { colW, padX, padY, nodeH } = meta;
  // compute max rows per stage
  const byStage = new Map();
  for (const [id, nl] of state.nodeLayout.entries()) {
    const si = nl.stage;
    byStage.set(si, (byStage.get(si) || 0) + 1);
  }
  let maxRows = 1;
  for (const v of byStage.values()) maxRows = Math.max(maxRows, v);

  const totalStages = Math.max(stages.length, (Math.max(-1, ...Array.from(state.nodeLayout.values()).map(n=>n.stage)) + 1));
  ctx.save();
  ctx.font = '11px "IBM Plex Mono", monospace';
  ctx.fillStyle = '#6f8091';
  ctx.textAlign = 'left';
  for (let si = 0; si < totalStages; si++) {
    const x = padX + si * colW;
    ctx.fillStyle = '#6f8091';
    ctx.fillText(`STAGE ${si}`, x, padY - 18);
    // subtle divider
    ctx.strokeStyle = '#151b22';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(x + colW - 40, padY - 30);
    ctx.lineTo(x + colW - 40, padY + maxRows * 84);
    ctx.stroke();
  }
  ctx.restore();
}

function drawEdge(aN, bN, stroke, width, alpha, isCycle) {
  const x1 = aN.x + aN.w;
  const y1 = aN.y + aN.h / 2;
  const x2 = bN.x;
  const y2 = bN.y + bN.h / 2;
  const dx = Math.max(40, (x2 - x1) * 0.5);

  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.strokeStyle = stroke;
  ctx.lineWidth = width;
  if (isCycle) ctx.setLineDash([6, 4]);
  ctx.beginPath();
  ctx.moveTo(x1, y1);
  ctx.bezierCurveTo(x1 + dx, y1, x2 - dx, y2, x2, y2);
  ctx.stroke();
  ctx.setLineDash([]);

  // arrowhead
  const angle = Math.atan2(y2 - (y2), x2 - (x2 - dx)); // approx horizontal at end
  // compute tangent at end of bezier (t=1)
  const t = 1;
  const p0 = {x:x1,y:y1}, p1={x:x1+dx,y:y1}, p2={x:x2-dx,y:y2}, p3={x:x2,y:y2};
  const dxT = 3*(1-t)*(1-t)*(p1.x-p0.x) + 6*(1-t)*t*(p2.x-p1.x) + 3*t*t*(p3.x-p2.x);
  const dyT = 3*(1-t)*(1-t)*(p1.y-p0.y) + 6*(1-t)*t*(p2.y-p1.y) + 3*t*t*(p3.y-p2.y);
  const ang = Math.atan2(dyT, dxT);
  const ah = 7;
  ctx.fillStyle = stroke;
  ctx.beginPath();
  ctx.moveTo(x2, y2);
  ctx.lineTo(x2 - ah * Math.cos(ang - Math.PI/7), y2 - ah * Math.sin(ang - Math.PI/7));
  ctx.lineTo(x2 - ah * Math.cos(ang + Math.PI/7), y2 - ah * Math.sin(ang + Math.PI/7));
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

function drawNode(node, nl, flags) {
  const { isSel, isHover, isCycle, isUp, isDown, dimmed } = flags;
  const c = nodeColor(node.kind);
  let stroke = c.stroke;
  let fill = c.fill;
  let lineW = 1.2;

  if (isCycle) { stroke = '#ff6b7a'; fill = '#2a1519'; lineW = 1.8; }
  if (isUp) { stroke = '#7cc7ff'; fill = '#132334'; lineW = 1.8; }
  if (isDown) { stroke = '#ffcc66'; fill = '#2a2214'; lineW = 1.8; }
  if (isSel) { stroke = '#7cf7c5'; fill = '#132b24'; lineW = 2.2; }

  ctx.save();
  if (dimmed) ctx.globalAlpha = 0.25;

  // shadow/glow
  if (isSel || isHover) {
    ctx.shadowColor = stroke;
    ctx.shadowBlur = 14;
  }

  roundRect(ctx, nl.x, nl.y, nl.w, nl.h, 8);
  ctx.fillStyle = fill;
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.strokeStyle = stroke;
  ctx.lineWidth = lineW;
  ctx.stroke();

  // left accent bar
  ctx.save();
  ctx.beginPath();
  roundRect(ctx, nl.x, nl.y, nl.w, nl.h, 8);
  ctx.clip();
  ctx.fillStyle = stroke;
  ctx.globalAlpha = dimmed ? 0.25 : 0.9;
  ctx.fillRect(nl.x, nl.y, 4, nl.h);
  ctx.restore();

  // label
  ctx.fillStyle = c.text;
  ctx.font = '600 12px "IBM Plex Sans", sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  const maxTextW = nl.w - 18;
  let label = node.label || node.id;
  label = truncateText(ctx, label, maxTextW);
  ctx.globalAlpha = dimmed ? 0.25 : 1;
  ctx.fillText(label, nl.x + 12, nl.y + 20);

  // kind badge
  ctx.font = '10px "IBM Plex Mono", monospace';
  ctx.fillStyle = '#9fb1c2';
  const kind = (node.kind || 'unknown').toLowerCase();
  ctx.fillText(kind, nl.x + 12, nl.y + 38);

  // cycle indicator
  if (isCycle) {
    ctx.fillStyle = '#ff6b7a';
    ctx.font = 'bold 10px "IBM Plex Mono", monospace';
    ctx.textAlign = 'right';
    ctx.fillText('CYCLE', nl.x + nl.w - 10, nl.y + 38);
    ctx.textAlign = 'left';
  }

  ctx.restore();
}

function truncateText(ctx, text, maxW) {
  if (ctx.measureText(text).width <= maxW) return text;
  let t = text;
  while (t.length > 1 && ctx.measureText(t + '…').width > maxW) t = t.slice(0, -1);
  return t + '…';
}

function hitTest(worldX, worldY) {
  // topmost last
  const a = getAnalysis();
  if (!a) return null;
  for (let i = a.graph.nodes.length - 1; i >= 0; i--) {
    const n = a.graph.nodes[i];
    const nl = state.nodeLayout.get(n.id);
    if (!nl) continue;
    if (worldX >= nl.x && worldX <= nl.x + nl.w && worldY >= nl.y && worldY <= nl.y + nl.h) return n.id;
  }
  return null;
}

function bindCanvasEvents() {
  canvas.addEventListener('mousedown', (e) => {
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const w = screenToWorld(sx, sy);
    const hit = hitTest(w.x, w.y);
    if (hit) {
      state.selectedNodeId = hit;
      renderInspector();
      draw();
      updateSelectionSummary();
      syncInspectorSheetForSelection();
    } else {
      state.isPanning = true;
      state.panStart = { x: e.clientX, y: e.clientY, tx: state.transform.x, ty: state.transform.y };
    }
  });
  window.addEventListener('mousemove', (e) => {
    if (state.isPanning && state.panStart) {
      state.transform.x = state.panStart.tx + (e.clientX - state.panStart.x);
      state.transform.y = state.panStart.ty + (e.clientY - state.panStart.y);
      draw();
      return;
    }
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    if (sx < 0 || sy < 0 || sx > rect.width || sy > rect.height) return;
    const w = screenToWorld(sx, sy);
    const hit = hitTest(w.x, w.y);
    if (hit !== state.hoveredNodeId) {
      state.hoveredNodeId = hit;
      canvas.style.cursor = hit ? 'pointer' : 'grab';
      updateHoverSummary();
      draw();
    }
  });
  window.addEventListener('mouseup', () => { state.isPanning = false; state.panStart = null; });

  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const worldBefore = screenToWorld(sx, sy);
    const zoomFactor = e.deltaY < 0 ? 1.1 : 0.9;
    const newK = Math.min(2.5, Math.max(0.25, state.transform.k * zoomFactor));
    state.transform.k = newK;
    // keep world point under cursor
    state.transform.x = sx - worldBefore.x * newK;
    state.transform.y = sy - worldBefore.y * newK;
    draw();
  }, { passive: false });

  // touch support (pan + pinch zoom)
  let touchStart = null;
  let pinchStart = null;
  const touchDist = (ts) => {
    const dx = ts[0].clientX - ts[1].clientX;
    const dy = ts[0].clientY - ts[1].clientY;
    return Math.hypot(dx, dy);
  };
  const touchMid = (ts, rect) => ({
    x: ((ts[0].clientX + ts[1].clientX) / 2) - rect.left,
    y: ((ts[0].clientY + ts[1].clientY) / 2) - rect.top,
  });
  canvas.addEventListener('touchstart', (e) => {
    if (e.touches.length === 2) {
      const rect = canvas.getBoundingClientRect();
      pinchStart = {
        dist: touchDist(e.touches),
        k: state.transform.k,
        tx: state.transform.x,
        ty: state.transform.y,
        mid: touchMid(e.touches, rect),
      };
      touchStart = null;
      return;
    }
    if (e.touches.length !== 1) return;
    const t = e.touches[0];
    const rect = canvas.getBoundingClientRect();
    const sx = t.clientX - rect.left;
    const sy = t.clientY - rect.top;
    const w = screenToWorld(sx, sy);
    const hit = hitTest(w.x, w.y);
    if (hit) {
      state.selectedNodeId = hit;
      renderInspector();
      draw();
      updateSelectionSummary();
      syncInspectorSheetForSelection();
    } else {
      touchStart = { x: t.clientX, y: t.clientY, tx: state.transform.x, ty: state.transform.y };
    }
  }, { passive: true });
  canvas.addEventListener('touchmove', (e) => {
    if (e.touches.length === 2 && pinchStart) {
      e.preventDefault();
      const rect = canvas.getBoundingClientRect();
      const dist = touchDist(e.touches);
      const ratio = dist / (pinchStart.dist || dist);
      const newK = Math.min(2.5, Math.max(0.25, pinchStart.k * ratio));
      const mid = touchMid(e.touches, rect);
      // keep world point under pinch midpoint stable
      const worldBefore = {
        x: (pinchStart.mid.x - pinchStart.tx) / pinchStart.k,
        y: (pinchStart.mid.y - pinchStart.ty) / pinchStart.k,
      };
      state.transform.k = newK;
      state.transform.x = mid.x - worldBefore.x * newK;
      state.transform.y = mid.y - worldBefore.y * newK;
      draw();
      return;
    }
    if (!touchStart || e.touches.length !== 1) return;
    const t = e.touches[0];
    state.transform.x = touchStart.tx + (t.clientX - touchStart.x);
    state.transform.y = touchStart.ty + (t.clientY - touchStart.y);
    draw();
  }, { passive: false });
  canvas.addEventListener('touchend', (e) => {
    if (e.touches.length < 2) pinchStart = null;
    if (e.touches.length === 0) touchStart = null;
  });
}

function zoom(delta) {
  const rect = canvas.getBoundingClientRect();
  const sx = rect.width / 2;
  const sy = rect.height / 2;
  const worldBefore = screenToWorld(sx, sy);
  const newK = Math.min(2.5, Math.max(0.25, state.transform.k * delta));
  state.transform.k = newK;
  state.transform.x = sx - worldBefore.x * newK;
  state.transform.y = sy - worldBefore.y * newK;
  draw();
}

function resetView() {
  state.transform = { x: 40, y: 40, k: 1 };
  draw();
}

function fitView() {
  const a = getAnalysis();
  if (!a || !a.graph || a.graph.nodes.length === 0 || state.nodeLayout.size === 0) {
    resetView();
    return;
  }
  const rect = canvas.getBoundingClientRect();
  const W = rect.width;
  const H = rect.height;
  if (W <= 0 || H <= 0) return;

  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const nl of state.nodeLayout.values()) {
    minX = Math.min(minX, nl.x);
    minY = Math.min(minY, nl.y);
    maxX = Math.max(maxX, nl.x + nl.w);
    maxY = Math.max(maxY, nl.y + nl.h);
  }
  if (!isFinite(minX)) { resetView(); return; }

  const pad = 40;
  const gw = Math.max(1, maxX - minX);
  const gh = Math.max(1, maxY - minY);
  const availW = Math.max(80, W - pad * 2);
  const availH = Math.max(80, H - pad * 2);
  let k = Math.min(availW / gw, availH / gh);
  k = Math.min(1.4, Math.max(0.25, k));

  const contentW = gw * k;
  const contentH = gh * k;
  state.transform.k = k;
  state.transform.x = (W - contentW) / 2 - minX * k;
  state.transform.y = (H - contentH) / 2 - minY * k;
  draw();
}

function isMobileSheetMode() {
  return window.matchMedia('(max-width: 899px)').matches;
}

function openInspectorSheet() {
  const panel = $('inspector-panel');
  const backdrop = $('sheet-backdrop');
  if (!panel || !backdrop) return;
  state.inspectorSheetOpen = true;
  panel.classList.add('sheet-open');
  backdrop.classList.add('visible');
  backdrop.setAttribute('aria-hidden', 'false');
}

function closeInspectorSheet() {
  const panel = $('inspector-panel');
  const backdrop = $('sheet-backdrop');
  if (!panel || !backdrop) return;
  state.inspectorSheetOpen = false;
  panel.classList.remove('sheet-open');
  panel.style.transform = '';
  backdrop.classList.remove('visible');
  backdrop.setAttribute('aria-hidden', 'true');
}

function syncInspectorSheetForSelection() {
  if (state.selectedNodeId && isMobileSheetMode()) openInspectorSheet();
}

function updateSelectionSummary() {
  const a = getAnalysis();
  const sel = state.selectedNodeId;
  const sheetName = $('sheet-node-name');
  if (!a || !sel) {
    $('selection-summary').textContent = 'No node selected.';
    if (sheetName) sheetName.textContent = 'Select a node';
    return;
  }
  const blast = getBlastSets();
  $('selection-summary').textContent = `Selected: ${sel}  ·  upstream ${blast.up.size}  ·  downstream ${blast.down.size}`;
  if (sheetName) sheetName.textContent = sel;
}

function updateHoverSummary() {
  const a = getAnalysis();
  const h = state.hoveredNodeId;
  if (!a || !h) { $('hover-summary').textContent = ''; return; }
  const n = a.graph.nodes.find(x => x.id === h);
  if (!n) { $('hover-summary').textContent = ''; return; }
  const stage = getNodeStage(h);
  $('hover-summary').textContent = `${n.id}  [${n.kind}]  stage ${stage ?? '?'}`;
}

function getNodeStage(id) {
  const a = getAnalysis();
  if (!a) return null;
  for (let i = 0; i < (a.topo.stages || []).length; i++) {
    if (a.topo.stages[i].includes(id)) return i;
  }
  if ((a.topo.cycle_nodes || []).includes(id)) return 'cycle';
  return null;
}

function renderStats() {
  const a = getAnalysis();
  if (!a) {
    $('stat-nodes').textContent = '0';
    $('stat-edges').textContent = '0';
    $('stat-stages').textContent = '0';
    $('stat-cycles').textContent = '0';
    $('stat-cycles').classList.remove('danger');
    return;
  }
  $('stat-nodes').textContent = String(a.graph.nodes.length);
  $('stat-edges').textContent = String(a.graph.edges.length);
  $('stat-stages').textContent = String((a.topo.stages || []).length);
  const cyc = (a.scc.cycle_components || []).length;
  $('stat-cycles').textContent = String(cyc);
  $('stat-cycles').classList.toggle('danger', cyc > 0);
}

function renderWarnings() {
  const a = getAnalysis();
  const list = $('warnings-list');
  list.innerHTML = '';
  const warnings = (a && a.warnings) ? a.warnings : [];
  $('warning-count').textContent = String(warnings.length);
  if (warnings.length === 0) {
    const li = document.createElement('li');
    li.className = 'warnings-empty';
    li.textContent = 'No warnings.';
    list.appendChild(li);
    return;
  }
  for (const w of warnings) {
    const li = document.createElement('li');
    li.className = 'warning-item';
    li.textContent = w;
    list.appendChild(li);
  }
}

function renderJoinSuggestions() {
  const a = getAnalysis();
  const box = $('join-list');
  box.innerHTML = '';
  const sugg = (a && a.join_suggestions) ? a.join_suggestions : [];
  $('join-count').textContent = String(sugg.length);
  if (sugg.length === 0) {
    box.innerHTML = '<div class="join-empty">No suggestions yet. Load two or more CSVs with overlapping values to compute Jaccard overlaps.</div>';
    return;
  }
  for (const s of sugg.slice(0, 30)) {
    const pct = (s.jaccard * 100).toFixed(1);
    const el = document.createElement('div');
    el.className = 'join-item';
    el.innerHTML = `
      <div class="join-top">
        <div class="join-cols">
          <span class="join-col mono">${escapeHtml(s.left_table)}.<span class="hl">${escapeHtml(s.left_column)}</span></span>
          <span class="join-arrow">↔</span>
          <span class="join-col mono">${escapeHtml(s.right_table)}.<span class="hl">${escapeHtml(s.right_column)}</span></span>
        </div>
        <div class="join-score">${pct}%</div>
      </div>
      <div class="join-meta mono">J=${s.jaccard.toFixed(4)}  |A∩B|=${s.intersection_size}  |A∪B|=${s.union_size}  |A|=${s.left_distinct}  |B|=${s.right_distinct}</div>
      <div class="join-bar"><div class="join-bar-fill" style="width:${Math.max(2, s.jaccard*100)}%"></div></div>
    `;
    box.appendChild(el);
  }
}

function renderInspector() {
  const a = getAnalysis();
  const sel = state.selectedNodeId;
  const empty = $('inspector-empty');
  const body = $('inspector-body');
  if (!a || !sel) {
    empty.style.display = 'block';
    body.style.display = 'none';
    return;
  }
  const node = a.graph.nodes.find(n => n.id === sel);
  if (!node) {
    empty.style.display = 'block';
    body.style.display = 'none';
    return;
  }
  empty.style.display = 'none';
  body.style.display = 'block';

  $('insp-name').textContent = node.label || node.id;
  $('insp-kind').textContent = kindLabel(node.kind);
  $('insp-kind').className = 'kind-badge kind-' + (node.kind || 'unknown');
  $('insp-source').textContent = node.source ? `source: ${node.source}` : `id: ${node.id}`;

  // degrees
  const inDeg = a.graph.edges.filter(e => e.to === sel).length;
  const outDeg = a.graph.edges.filter(e => e.from === sel).length;
  $('insp-in').textContent = String(inDeg);
  $('insp-out').textContent = String(outDeg);
  const stage = getNodeStage(sel);
  $('insp-stage').textContent = stage === null ? '—' : String(stage);
  const inCycle = (a.scc.cycle_components || []).some(comp => comp.includes(sel));
  $('insp-cycle').textContent = inCycle ? 'YES' : 'no';
  $('insp-cycle').className = 'metric-value ' + (inCycle ? 'danger' : '');

  // blast radius via wasm for accuracy (and to satisfy "uses engine" feel)
  let br = null;
  try {
    br = blast_radius_query({
      graph: a.graph,
      target: sel,
      column: null,
    });
  } catch (e) {
    console.warn('blast_radius_query failed, falling back to local', e);
    const local = getBlastSets();
    br = {
      target: sel,
      upstream: Array.from(local.up).map(id => ({ id, distance: 1 })),
      downstream: Array.from(local.down).map(id => ({ id, distance: 1 })),
      upstream_roots: [],
    };
  }
  const up = (br.upstream || []).slice().sort((x,y) => x.distance - y.distance || x.id.localeCompare(y.id));
  const down = (br.downstream || []).slice().sort((x,y) => x.distance - y.distance || x.id.localeCompare(y.id));
  $('insp-br-summary').textContent = `${up.length} up / ${down.length} down`;

  const upList = $('insp-upstream');
  upList.innerHTML = '';
  if (up.length === 0) upList.innerHTML = '<li class="blast-empty">No upstream dependencies.</li>';
  for (const item of up) {
    const li = document.createElement('li');
    li.className = 'blast-item';
    li.innerHTML = `<span class="blast-id">${escapeHtml(item.id)}</span><span class="blast-hop">h${item.distance}</span>`;
    li.addEventListener('click', () => { state.selectedNodeId = item.id; renderInspector(); draw(); updateSelectionSummary(); syncInspectorSheetForSelection(); });
    upList.appendChild(li);
  }

  const downList = $('insp-downstream');
  downList.innerHTML = '';
  if (down.length === 0) downList.innerHTML = '<li class="blast-empty">No downstream dependents.</li>';
  for (const item of down) {
    const li = document.createElement('li');
    li.className = 'blast-item';
    li.innerHTML = `<span class="blast-id">${escapeHtml(item.id)}</span><span class="blast-hop">h${item.distance}</span>`;
    li.addEventListener('click', () => { state.selectedNodeId = item.id; renderInspector(); draw(); updateSelectionSummary(); syncInspectorSheetForSelection(); });
    downList.appendChild(li);
  }

  // columns
  renderColumns(node, a);
}

function renderColumns(node, analysis) {
  const box = $('insp-columns');
  box.innerHTML = '';
  const cols = node.columns || [];
  $('insp-col-count').textContent = String(cols.length);

  // find CSV profile for this node if any
  const profile = (analysis.csv_profiles || []).find(p => {
    const base = (p.file_name || '').replace(/\.csv$/i,'').toLowerCase();
    return base === node.id.toLowerCase() || base === (node.label || '').toLowerCase();
  });

  if (cols.length === 0) {
    box.innerHTML = '<div class="columns-empty">No column metadata available for this node.</div>';
    return;
  }

  for (const colName of cols) {
    const colProfile = profile ? profile.columns.find(c => c.name === colName) : null;
    const el = document.createElement('div');
    el.className = 'column-item';
    if (colProfile) {
      const hll = colProfile.hll || {};
      const bloom = colProfile.bloom || {};
      const nullPct = (colProfile.null_rate * 100).toFixed(1);
      const est = Math.round(colProfile.distinct_estimate);
      const exact = colProfile.distinct_exact;
      const fp = (bloom.estimated_fp_rate * 100).toFixed(3);
      const fill = (bloom.fill_ratio * 100).toFixed(1);
      el.innerHTML = `
        <div class="column-top">
          <span class="column-name mono">${escapeHtml(colName)}</span>
          <span class="type-badge">${escapeHtml(colProfile.inferred_type)}</span>
        </div>
        <div class="column-metrics mono">
          <span title="Null rate">null ${nullPct}%</span>
          <span title="Exact distinct count">distinct ${exact}</span>
          <span title="HyperLogLog estimate">HLL ≈ ${est}</span>
        </div>
        <div class="column-metrics mono muted">
          <span title="HyperLogLog standard error">σ≈${(hll.standard_error_pct||0).toFixed(2)}%</span>
          <span title="Bloom filter false positive probability">Bloom p≈${fp}%</span>
          <span title="Bloom filter fill ratio">fill ${fill}%</span>
        </div>
        <div class="column-metrics mono muted">
          <span title="HyperLogLog memory (registers)">HLL ${hll.m_registers||0} regs / ${hll.memory_bytes||0}B</span>
          <span title="Bloom filter bits / hashes">Bloom m=${bloom.m_bits||0} k=${bloom.k_hashes||0}</span>
        </div>
      `;
    } else {
      el.innerHTML = `
        <div class="column-top">
          <span class="column-name mono">${escapeHtml(colName)}</span>
          <span class="type-badge muted">SQL field</span>
        </div>
      `;
    }
    box.appendChild(el);
  }
}

function renderAll() {
  const a = getAnalysis();
  computeLayout(a);
  renderStats();
  renderWarnings();
  renderJoinSuggestions();
  renderInspector();
  updateSelectionSummary();
  updateHoverSummary();

  const hasGraph = a && a.graph && a.graph.nodes && a.graph.nodes.length > 0;
  $('canvas-empty').style.display = hasGraph ? 'none' : 'flex';
  draw();
  if (hasGraph) {
    // Auto-fit after layout so all stages are visible on first render.
    requestAnimationFrame(() => fitView());
  }
}

async function loadSampleFiles() {
  const sampleNames = [
    'raw_users.csv',
    'raw_orders.csv',
    'raw_payments.csv',
    'stg_users.sql',
    'stg_orders.sql',
    'stg_payments.sql',
    'dim_customers.sql',
    'fct_revenue.sql',
  ];
  const includeCycle = $('toggle-cycle').checked;
  if (includeCycle) sampleNames.push('bad_cycle.sql');

  const loaded = [];
  for (const name of sampleNames) {
    try {
      const res = await fetch(`./samples/${name}`);
      if (!res.ok) throw new Error(`HTTP ${res.status} for ${name}`);
      const content = await res.text();
      loaded.push({ name, content, kind: fileKind(name) });
    } catch (e) {
      console.error('Failed to load sample', name, e);
    }
  }
  if (loaded.length === 0) {
    // Fallback: embedded minimal sample (in case opened as file:// without server)
    loaded.push(...embeddedSample());
  }

  // If cycle toggle is off, also remove bad_cycle from workspace
  if (!includeCycle) {
    state.files = state.files.filter(f => f.name !== 'bad_cycle.sql');
  }

  upsertFiles(loaded);
  // If cycle toggle off but bad_cycle was loaded before, remove it
  if (!includeCycle) {
    state.files = state.files.filter(f => f.name !== 'bad_cycle.sql');
    refreshFileList();
  }
  await runAnalysis();
  // auto-select an interesting node
  const a = getAnalysis();
  if (a && !state.selectedNodeId) {
    const preferred = ['fct_revenue', 'dim_customers', 'stg_orders'];
    for (const id of preferred) {
      if (a.graph.nodes.find(n => n.id === id)) { state.selectedNodeId = id; break; }
    }
    if (!state.selectedNodeId && a.graph.nodes.length > 0) state.selectedNodeId = a.graph.nodes[0].id;
    renderInspector();
    updateSelectionSummary();
    draw();
    syncInspectorSheetForSelection();
  } else if (state.selectedNodeId) {
    syncInspectorSheetForSelection();
  }
}

function embeddedSample() {
  // Minimal fallback for file:// usage
  return [
    { name: 'raw_users.csv', kind: 'csv', content: 'id,name,email,plan,created_at\n1,Alice Johnson,alice@example.com,pro,2025-01-10\n2,Bob Smith,bob@example.com,free,2025-01-12\n3,Cara Lee,cara@example.com,pro,2025-02-01\n4,Diego Patel,diego@example.com,team,2025-02-14\n' },
    { name: 'raw_orders.csv', kind: 'csv', content: 'order_id,user_id,amount,status,order_date\n1001,1,120.50,completed,2025-02-01\n1002,2,35.00,completed,2025-02-03\n1003,1,89.99,completed,2025-02-10\n1004,3,220.00,refunded,2025-02-15\n1005,4,560.00,completed,2025-02-20\n' },
    { name: 'stg_users.sql', kind: 'sql', content: 'CREATE VIEW stg_users AS\nSELECT id AS user_id, name, email, plan, created_at\nFROM raw_users;' },
    { name: 'stg_orders.sql', kind: 'sql', content: "CREATE VIEW stg_orders AS\nSELECT order_id, user_id, amount, status, order_date\nFROM raw_orders\nWHERE status != 'cancelled';" },
    { name: 'fct_revenue.sql', kind: 'sql', content: 'CREATE VIEW fct_revenue AS\nSELECT o.order_id, o.user_id, u.name AS customer_name, u.plan, o.amount\nFROM stg_orders o\nJOIN stg_users u ON o.user_id = u.user_id;' },
  ];
}

function bindUI() {
  const dz = $('dropzone');
  const fi = $('file-input');

  dz.addEventListener('click', () => fi.click());
  dz.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); fi.click(); } });
  dz.addEventListener('dragover', (e) => { e.preventDefault(); dz.classList.add('dragover'); });
  dz.addEventListener('dragleave', () => dz.classList.remove('dragover'));
  dz.addEventListener('drop', async (e) => {
    e.preventDefault();
    dz.classList.remove('dragover');
    if (e.dataTransfer && e.dataTransfer.files) await handleFileInput(e.dataTransfer.files);
  });
  fi.addEventListener('change', async (e) => {
    if (e.target.files) await handleFileInput(e.target.files);
    fi.value = '';
  });

  $('btn-sample').addEventListener('click', loadSampleFiles);
  $('btn-sample-2').addEventListener('click', loadSampleFiles);
  const pickBtn = $('btn-pick-files');
  if (pickBtn) pickBtn.addEventListener('click', () => fi.click());
  $('btn-reset').addEventListener('click', clearWorkspace);
  $('btn-zoom-in').addEventListener('click', () => zoom(1.15));
  $('btn-zoom-out').addEventListener('click', () => zoom(0.87));
  $('btn-zoom-reset').addEventListener('click', resetView);
  const fitBtn = $('btn-fit');
  if (fitBtn) fitBtn.addEventListener('click', fitView);

  $('toggle-cycle').addEventListener('change', async () => {
    // if samples are loaded, reload to reflect toggle
    const hasSamples = state.files.some(f => f.name === 'raw_users.csv' || f.name === 'fct_revenue.sql');
    if (hasSamples) await loadSampleFiles();
  });

  $('file-list').addEventListener('click', (e) => {
    const btn = e.target.closest('[data-remove]');
    if (btn) removeFile(btn.getAttribute('data-remove'));
  });

  const filesToggle = $('files-toggle');
  if (filesToggle) {
    filesToggle.addEventListener('click', () => {
      state.filesExpanded = !state.filesExpanded;
      refreshFileList();
    });
  }

  // Step 4: topbar menu (Reset/Source)
  const menuBtn = $('btn-menu');
  const menu = $('topbar-menu');
  const closeMenu = () => { if (menu) { menu.hidden = true; menuBtn && menuBtn.setAttribute('aria-expanded', 'false'); } };
  const openMenu = () => { if (menu) { menu.hidden = false; menuBtn && menuBtn.setAttribute('aria-expanded', 'true'); } };
  if (menuBtn && menu) {
    menuBtn.addEventListener('click', (e) => { e.stopPropagation(); menu.hidden ? openMenu() : closeMenu(); });
    menu.addEventListener('click', (e) => {
      const item = e.target.closest('button, a');
      if (item) closeMenu();
    });
    document.addEventListener('click', (e) => { if (!menu.hidden && !e.target.closest('.menu-wrap')) closeMenu(); });
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') closeMenu(); });
  }

  // Step 6: inspector bottom sheet (mobile)
  const backdrop = $('sheet-backdrop');
  const closeBtn = $('btn-close-inspector');
  const handle = $('sheet-handle');
  const panel = $('inspector-panel');
  if (backdrop) backdrop.addEventListener('click', closeInspectorSheet);
  if (closeBtn) closeBtn.addEventListener('click', closeInspectorSheet);
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && state.inspectorSheetOpen) closeInspectorSheet();
  });
  window.addEventListener('resize', () => {
    if (!isMobileSheetMode()) {
      // Desktop: sheet state/transform should not affect inline panel.
      const p = $('inspector-panel');
      const b = $('sheet-backdrop');
      if (p) p.style.transform = '';
      if (b) { b.classList.remove('visible'); b.setAttribute('aria-hidden', 'true'); }
      state.inspectorSheetOpen = false;
    }
  });

  // Drag handle down to close
  if (handle && panel) {
    let drag = null;
    const onStart = (y) => { drag = { startY: y, dy: 0 }; panel.style.transition = 'none'; };
    const onMove = (y) => {
      if (!drag) return;
      drag.dy = Math.max(0, y - drag.startY);
      panel.style.transform = `translateY(${drag.dy}px)`;
    };
    const onEnd = () => {
      if (!drag) return;
      const shouldClose = drag.dy > 80;
      panel.style.transition = '';
      panel.style.transform = '';
      drag = null;
      if (shouldClose) closeInspectorSheet();
    };
    handle.addEventListener('touchstart', (e) => { if (e.touches.length === 1) onStart(e.touches[0].clientY); }, { passive: true });
    handle.addEventListener('touchmove', (e) => { if (drag && e.touches.length === 1) { onMove(e.touches[0].clientY); e.preventDefault(); } }, { passive: false });
    handle.addEventListener('touchend', onEnd);
    // mouse fallback (desktop devtools testing)
    handle.addEventListener('mousedown', (e) => { onStart(e.clientY); e.preventDefault(); });
    window.addEventListener('mousemove', (e) => { if (drag) onMove(e.clientY); });
    window.addEventListener('mouseup', () => { if (drag) onEnd(); });
  }

  window.addEventListener('resize', () => {
    // debounce lightly
    clearTimeout(window.__lf_resize);
    window.__lf_resize = setTimeout(resizeCanvas, 60);
  });
}

function showErrorBanner(msg) {
  setMeta(msg);
  const el = document.getElementById('parse-meta');
  if (el) { el.style.color = '#f2a6a6'; el.textContent = msg; }
  console.error('[lineageforge]', msg);
}

window.addEventListener('error', (e) => {
  const msg = 'Error: ' + (e && e.message ? e.message : String(e));
  showErrorBanner(msg);
});
window.addEventListener('unhandledrejection', (e) => {
  const r = e && e.reason;
  const msg = 'Promise error: ' + (r && (r.stack || r.message) ? (r.stack || r.message) : String(r));
  showErrorBanner(msg);
});

async function main() {
  bindUI();
  bindCanvasEvents();
  refreshFileList();
  resizeCanvas();
  setEngineStatus('', 'Loading engine…');
  try { renderAll(); } catch (e) { console.warn('initial render failed', e); }
  await boot();
  if (state.wasmReady) {
    try {
      await loadSampleFiles();
    } catch (e) {
      const msg = 'Sample load failed: ' + (e && (e.stack || e.message) ? (e.stack || e.message) : String(e));
      showErrorBanner(msg);
      setEngineStatus('ok', 'Engine ready (Wasm)');
    }
  } else {
    console.error('[lineageforge] engine did not initialize');
  }
}

main().catch(err => {
  console.error(err);
  const msg = String(err && (err.stack || err.message) ? (err.stack || err.message) : String(err));
  setEngineStatus('err', 'Engine error');
  showErrorBanner(msg);
});
