/* Basalt 全站背景：缓慢漂移的星座网络 + 微光栅格（Canvas 2D，无依赖，低对比不抢内容） */
(function () {
  'use strict';
  if (!document.body) return;
  var cv = document.createElement('canvas');
  cv.id = 'bg-fx';
  cv.setAttribute('aria-hidden', 'true');
  document.body.insertBefore(cv, document.body.firstChild);
  var ctx = cv.getContext('2d');
  if (!ctx) return;
  var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var W = 0, H = 0, DPR = 1, dots = [], t = 0, last = 0, running = true;
  var mouse = { x: -9999, y: -9999 };
  var CYAN = '63,200,255';

  function initDots() {
    var n = Math.max(26, Math.min(84, Math.round(W * H / 26000)));
    dots = [];
    for (var i = 0; i < n; i++) {
      dots.push({
        x: Math.random() * W, y: Math.random() * H,
        vx: (Math.random() - 0.5) * 0.16, vy: (Math.random() - 0.5) * 0.16,
        r: 0.6 + Math.random() * 1.1, ph: Math.random() * 6.283
      });
    }
  }
  function resize() {
    W = window.innerWidth; H = window.innerHeight;
    DPR = Math.min(window.devicePixelRatio || 1, 1.5);
    cv.width = Math.round(W * DPR); cv.height = Math.round(H * DPR);
    ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
    initDots();
    if (reduce) drawStatic();
  }
  function drawStatic() {
    ctx.clearRect(0, 0, W, H);
    drawGrid();
    ctx.fillStyle = 'rgba(' + CYAN + ',0.35)';
    dots.forEach(function (d) { ctx.beginPath(); ctx.arc(d.x, d.y, d.r, 0, 6.283); ctx.fill(); });
  }
  function drawGrid() {
    ctx.strokeStyle = 'rgba(' + CYAN + ',0.028)';
    ctx.lineWidth = 1;
    for (var x = 0; x < W; x += 64) { ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, H); ctx.stroke(); }
    for (var y = 0; y < H; y += 64) { ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(W, y); ctx.stroke(); }
  }
  function frame(now) {
    if (!running) return;
    if (!last) last = now;
    var dt = Math.min((now - last) / 1000, 0.05); last = now;
    t += dt;
    ctx.clearRect(0, 0, W, H);
    drawGrid();

    var i, j, d, o;
    for (i = 0; i < dots.length; i++) {
      d = dots[i];
      d.x += d.vx; d.y += d.vy;
      // 鼠标轻微吸引
      var mx = mouse.x - d.x, my = mouse.y - d.y, md = Math.hypot(mx, my);
      if (md < 180 && md > 1) { d.x += (mx / md) * 0.22; d.y += (my / md) * 0.22; }
      if (d.x < -20) d.x = W + 20; if (d.x > W + 20) d.x = -20;
      if (d.y < -20) d.y = H + 20; if (d.y > H + 20) d.y = -20;
    }
    // 连线
    ctx.lineWidth = 1;
    for (i = 0; i < dots.length; i++) {
      for (j = i + 1; j < dots.length; j++) {
        var a = dots[i], b = dots[j];
        var dx = a.x - b.x, dy = a.y - b.y;
        var dist = dx * dx + dy * dy;
        if (dist < 15000) {
          var al = (1 - dist / 15000) * 0.13;
          ctx.strokeStyle = 'rgba(' + CYAN + ',' + al.toFixed(3) + ')';
          ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke();
        }
      }
    }
    // 节点
    for (i = 0; i < dots.length; i++) {
      d = dots[i];
      var tw = 0.45 + 0.55 * Math.sin(t * 1.1 + d.ph);
      ctx.fillStyle = 'rgba(' + CYAN + ',' + (0.18 + 0.3 * tw).toFixed(3) + ')';
      ctx.beginPath(); ctx.arc(d.x, d.y, d.r, 0, 6.283); ctx.fill();
    }
    // 偶发脉冲：沿最近两点间飞过的光点
    if (dots.length > 4 && Math.sin(t * 0.37) > 0.992) {
      o = dots[Math.floor(Math.random() * dots.length)];
      ctx.fillStyle = 'rgba(139,227,255,0.55)';
      ctx.beginPath(); ctx.arc(o.x, o.y, 1.8, 0, 6.283); ctx.fill();
    }
    requestAnimationFrame(frame);
  }

  window.addEventListener('resize', resize);
  window.addEventListener('mousemove', function (e) { mouse.x = e.clientX; mouse.y = e.clientY; }, { passive: true });
  document.addEventListener('visibilitychange', function () {
    if (document.hidden) { running = false; }
    else if (!reduce) { running = true; last = 0; requestAnimationFrame(frame); }
  });

  resize();
  if (!reduce) requestAnimationFrame(frame);
})();
