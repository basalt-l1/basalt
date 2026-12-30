/* Basalt 首页动态视觉：ML-DSA-87 格签名护盾（Canvas 2D，无依赖） */
(function () {
  'use strict';
  var cv = document.getElementById('viz-shield');
  if (!cv || !cv.getContext) return;
  var ctx = cv.getContext('2d');
  var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var W = 0, H = 0, DPR = 1, running = true, visible = true, t = 0, last = 0;
  var CYAN = '63,200,255', RED = '255,90,71', AMBER = '255,194,77';

  function resize() {
    var r = cv.getBoundingClientRect();
    if (!r.width || !r.height) return;
    DPR = Math.min(window.devicePixelRatio || 1, 2);
    W = r.width; H = r.height;
    cv.width = Math.round(W * DPR); cv.height = Math.round(H * DPR);
    ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
  }

  /* 3D 格点（5x5x5），旋转投影 */
  var N = 5, SP = 44, pts = [];
  for (var x = 0; x < N; x++) for (var y = 0; y < N; y++) for (var z = 0; z < N; z++) {
    pts.push({ x: (x - 2) * SP, y: (y - 2) * SP, z: (z - 2) * SP, ph: Math.random() * 6.283 });
  }
  var edges = [];
  function idx(x, y, z) { return (x * N + y) * N + z; }
  for (x = 0; x < N; x++) for (y = 0; y < N; y++) for (z = 0; z < N; z++) {
    if (x + 1 < N) edges.push([idx(x, y, z), idx(x + 1, y, z)]);
    if (y + 1 < N) edges.push([idx(x, y, z), idx(x, y + 1, z)]);
    if (z + 1 < N) edges.push([idx(x, y, z), idx(x, y, z + 1)]);
  }

  var particles = [], rings = [], flash = 0, spawnAcc = 0;

  function proj(p, ay, ax, cx, cy, cam) {
    // rotate Y
    var cy1 = Math.cos(ay), sy1 = Math.sin(ay);
    var x1 = p.x * cy1 - p.z * sy1;
    var z1 = p.x * sy1 + p.z * cy1;
    // rotate X
    var cx1 = Math.cos(ax), sx1 = Math.sin(ax);
    var y1 = p.y * cx1 - z1 * sx1;
    var z2 = p.y * sx1 + z1 * cx1;
    var k = cam / (cam + z2 + 260);
    return { x: cx + x1 * k, y: cy + y1 * k, k: k, z: z2 };
  }

  function spawnParticle(shieldR, cx, cy) {
    var a = Math.random() * Math.PI * 2;
    var r = shieldR * (1.55 + Math.random() * 0.7);
    var speed = 55 + Math.random() * 70;
    particles.push({
      x: cx + Math.cos(a) * r, y: cy + Math.sin(a) * r,
      vx: -Math.cos(a) * speed, vy: -Math.sin(a) * speed,
      a: a, r: r, life: 0, hit: false, hue: Math.random() < 0.5 ? RED : AMBER,
      spin: (Math.random() - 0.5) * 0.9
    });
  }

  function draw(now) {
    if (!running || !visible || !W) return;
    if (!last) last = now;
    var dt = Math.min((now - last) / 1000, 0.05);
    last = now;
    if (!reduce) t += dt;

    var cx = W / 2, cy = H / 2 - 6;
    var shieldR = Math.min(W, H) * 0.31;
    ctx.clearRect(0, 0, W, H);

    // 背景：同心网格
    ctx.save();
    ctx.strokeStyle = 'rgba(' + CYAN + ',0.045)';
    ctx.lineWidth = 1;
    var step = 38;
    for (var gx = (cx % step); gx < W; gx += step) { ctx.beginPath(); ctx.moveTo(gx, 0); ctx.lineTo(gx, H); ctx.stroke(); }
    for (var gy = (cy % step); gy < H; gy += step) { ctx.beginPath(); ctx.moveTo(0, gy); ctx.lineTo(W, gy); ctx.stroke(); }
    ctx.restore();

    // 格点旋转
    var ay = reduce ? 0.6 : t * 0.22;
    var ax = 0.52 + (reduce ? 0 : Math.sin(t * 0.17) * 0.10);
    var projPts = pts.map(function (p) {
      var q = proj(p, ay, ax, cx, cy, 620);
      return { x: q.x, y: q.y, k: q.k, z: q.z, ph: p.ph };
    });

    // 边
    ctx.lineWidth = 1;
    for (var i = 0; i < edges.length; i++) {
      var a = projPts[edges[i][0]], b = projPts[edges[i][1]];
      var depth = (a.z + b.z) / 2;
      var alpha = 0.05 + 0.11 * a.k;
      if (depth > 120) alpha *= 0.45;
      ctx.strokeStyle = 'rgba(' + CYAN + ',' + alpha.toFixed(3) + ')';
      ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke();
    }
    // 点
    for (i = 0; i < projPts.length; i++) {
      var p = projPts[i];
      var tw = reduce ? 0.8 : 0.55 + 0.45 * Math.sin(t * 1.6 + p.ph);
      var rad = Math.max(0.8, 2.3 * p.k);
      var al = (0.25 + 0.55 * tw) * (p.z > 140 ? 0.45 : 1);
      ctx.fillStyle = 'rgba(' + CYAN + ',' + al.toFixed(3) + ')';
      ctx.beginPath(); ctx.arc(p.x, p.y, rad, 0, 6.283); ctx.fill();
    }

    // 护盾环（旋转虚线弧 + 呼吸）
    var pulse = reduce ? 1 : 0.5 + 0.5 * Math.sin(t * 1.8);
    ctx.save();
    ctx.translate(cx, cy);
    ctx.strokeStyle = 'rgba(' + CYAN + ',' + (0.35 + 0.25 * pulse).toFixed(3) + ')';
    ctx.lineWidth = 1.5;
    ctx.beginPath(); ctx.arc(0, 0, shieldR, 0, 6.283); ctx.stroke();
    ctx.strokeStyle = 'rgba(' + CYAN + ',0.55)';
    ctx.lineWidth = 2;
    for (var k = 0; k < 3; k++) {
      var a0 = (reduce ? 0 : t * 0.5) + k * 2.094;
      ctx.beginPath(); ctx.arc(0, 0, shieldR + 9, a0, a0 + 1.15); ctx.stroke();
    }
    // 六边形刻度
    ctx.strokeStyle = 'rgba(' + CYAN + ',0.16)';
    ctx.lineWidth = 1;
    for (k = 0; k < 6; k++) {
      var ang = k * Math.PI / 3 + (reduce ? 0 : t * 0.08);
      ctx.beginPath();
      ctx.moveTo(Math.cos(ang) * (shieldR - 8), Math.sin(ang) * (shieldR - 8));
      ctx.lineTo(Math.cos(ang) * (shieldR + 18), Math.sin(ang) * (shieldR + 18));
      ctx.stroke();
    }
    // 命中闪光
    if (flash > 0.01) {
      ctx.strokeStyle = 'rgba(' + CYAN + ',' + (flash * 0.75).toFixed(3) + ')';
      ctx.lineWidth = 2.5;
      ctx.beginPath(); ctx.arc(0, 0, shieldR + (1 - flash) * 12, 0, 6.283); ctx.stroke();
      flash *= reduce ? 1 : 0.90;
    }
    ctx.restore();

    // 攻击粒子
    if (!reduce) {
      spawnAcc += dt;
      var interval = 0.16;
      while (spawnAcc > interval) { spawnAcc -= interval; if (particles.length < 70) spawnParticle(shieldR, cx, cy); }
    }
    for (i = particles.length - 1; i >= 0; i--) {
      var q = particles[i];
      if (!q.hit) {
        // 螺旋向内
        var dx = cx - q.x, dy = cy - q.y;
        var dist = Math.hypot(dx, dy) || 1;
        var ang = Math.atan2(dy, dx) + q.spin * dt * 1.6;
        q.x += Math.cos(ang) * 95 * dt;
        q.y += Math.sin(ang) * 95 * dt;
        q.life += dt;
        if (dist <= shieldR + 2 || q.life > 6) {
          q.hit = true; q.life = 0;
          flash = 1;
          rings.push({ x: q.x, y: q.y, r: 2, max: 16 + Math.random() * 14, a: 0.8, hue: q.hue });
        }
        ctx.fillStyle = 'rgba(' + q.hue + ',0.85)';
        ctx.beginPath(); ctx.arc(q.x, q.y, 2.2, 0, 6.283); ctx.fill();
        ctx.fillStyle = 'rgba(' + q.hue + ',0.18)';
        ctx.beginPath(); ctx.arc(q.x, q.y, 6.5, 0, 6.283); ctx.fill();
      } else {
        q.life += dt;
        if (q.life > 0.45) particles.splice(i, 1);
      }
    }

    // 命中溅射环
    for (i = rings.length - 1; i >= 0; i--) {
      var rg = rings[i];
      rg.r += dt * 70; rg.a -= dt * 2.2;
      if (rg.a <= 0) { rings.splice(i, 1); continue; }
      ctx.strokeStyle = 'rgba(' + rg.hue + ',' + Math.max(0, rg.a).toFixed(3) + ')';
      ctx.lineWidth = 1;
      ctx.beginPath(); ctx.arc(rg.x, rg.y, rg.r, 0, 6.283); ctx.stroke();
    }

    // 中心提示文字
    ctx.save();
    ctx.textAlign = 'center';
    ctx.font = '600 12px ui-monospace, Menlo, Consolas, monospace';
    ctx.fillStyle = 'rgba(230,242,250,0.92)';
    ctx.fillText('ML-DSA-87', cx, cy - 2);
    ctx.font = '10px ui-monospace, Menlo, Consolas, monospace';
    ctx.fillStyle = 'rgba(63,200,255,0.85)';
    ctx.fillText('LATTICE SHIELD', cx, cy + 15);
    ctx.restore();

    requestAnimationFrame(draw);
  }

  function start() { if (running) return; running = true; last = 0; requestAnimationFrame(draw); }
  function stop() { running = false; }

  resize();
  window.addEventListener('resize', function () { resize(); if (reduce) { running = true; last = 0; requestAnimationFrame(draw); } });

  if ('IntersectionObserver' in window) {
    new IntersectionObserver(function (es) {
      visible = es[0].isIntersecting;
      if (visible) { if (!running) { running = true; last = 0; requestAnimationFrame(draw); } }
      else { running = false; }
    }, { threshold: 0.05 }).observe(cv);
  }
  document.addEventListener('visibilitychange', function () {
    if (document.hidden) { stop(); } else if (visible) { start(); }
  });

  running = true;
  requestAnimationFrame(draw);
})();
