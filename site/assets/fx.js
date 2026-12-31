/* Basalt 全站交互反馈层：鼠标光晕 + 点击波纹 + 火花粒子（Canvas 2D，无依赖）
   叠在内容之上但 pointer-events:none，不影响任何点击；尊重 prefers-reduced-motion。 */
(function () {
  'use strict';
  if (!document.body) return;
  var reduce = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  /* 导航滚动状态：滚下去后收紧高度 + 加深投影 */
  var nav = document.querySelector('nav.top');
  function onScroll() {
    if (!nav) return;
    if (window.scrollY > 8) nav.classList.add('scrolled');
    else nav.classList.remove('scrolled');
  }
  window.addEventListener('scroll', onScroll, { passive: true });
  onScroll();
  if (reduce) return;

  var cv = document.createElement('canvas');
  cv.id = 'fx-cursor';
  cv.setAttribute('aria-hidden', 'true');
  document.body.appendChild(cv);
  var ctx = cv.getContext('2d');
  if (!ctx) return;

  var W = 0, H = 0, DPR = 1;
  var CYAN = '63,200,255', ICE = '180,238,255';
  var rings = [], sparks = [], trail = [];
  var ptr = { x: -9999, y: -9999, tx: -9999, ty: -9999, active: false };
  var raf = 0, last = 0, idle = 0;

  function resize() {
    W = window.innerWidth; H = window.innerHeight;
    DPR = Math.min(window.devicePixelRatio || 1, 1.5);
    cv.width = Math.round(W * DPR); cv.height = Math.round(H * DPR);
    ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
  }

  function kick() {
    idle = 0;
    if (!raf) { last = 0; raf = requestAnimationFrame(frame); }
  }

  function burst(x, y, strong) {
    var n = strong ? 3 : 2;
    for (var i = 0; i < n; i++) {
      rings.push({
        x: x, y: y, r: 2 + i * 5, max: (strong ? 110 : 78) + i * 26,
        life: 1, decay: strong ? 0.022 : 0.028, w: strong ? 2.2 : 1.5,
        col: i === 0 ? ICE : CYAN
      });
    }
    var count = strong ? 16 : 9;
    for (var k = 0; k < count; k++) {
      var a = Math.random() * 6.283, sp = (strong ? 1.6 : 1.0) + Math.random() * (strong ? 3.4 : 2.2);
      sparks.push({
        x: x, y: y, vx: Math.cos(a) * sp, vy: Math.sin(a) * sp - 0.35,
        r: 0.8 + Math.random() * 1.5, life: 1, decay: 0.018 + Math.random() * 0.02,
        col: Math.random() < 0.35 ? ICE : CYAN
      });
    }
    // 一次短暂的十字光斑
    sparks.push({ x: x, y: y, vx: 0, vy: 0, r: strong ? 9 : 6, life: 1, decay: 0.09, col: ICE, flash: true });
  }

  function frame(now) {
    if (!last) last = now;
    var dt = Math.min((now - last) / 16.667, 2.2); last = now;
    ctx.clearRect(0, 0, W, H);

    var busy = false, i, o;

    // 鼠标光晕跟随
    if (ptr.active) {
      ptr.x += (ptr.tx - ptr.x) * 0.22 * dt;
      ptr.y += (ptr.ty - ptr.y) * 0.22 * dt;
      var d = Math.hypot(ptr.tx - ptr.x, ptr.ty - ptr.y);
      if (d > 0.4) busy = true;
      var g = ctx.createRadialGradient(ptr.x, ptr.y, 0, ptr.x, ptr.y, 64);
      g.addColorStop(0, 'rgba(' + CYAN + ',0.16)');
      g.addColorStop(0.45, 'rgba(' + CYAN + ',0.055)');
      g.addColorStop(1, 'rgba(' + CYAN + ',0)');
      ctx.fillStyle = g;
      ctx.beginPath(); ctx.arc(ptr.x, ptr.y, 64, 0, 6.283); ctx.fill();
      ctx.fillStyle = 'rgba(' + ICE + ',0.85)';
      ctx.beginPath(); ctx.arc(ptr.x, ptr.y, 1.6, 0, 6.283); ctx.fill();
      if (idle < 6) { idle += dt; busy = true; }
    }

    // 拖尾光点
    for (i = trail.length - 1; i >= 0; i--) {
      o = trail[i];
      o.life -= 0.045 * dt;
      if (o.life <= 0) { trail.splice(i, 1); continue; }
      ctx.fillStyle = 'rgba(' + CYAN + ',' + (o.life * 0.35).toFixed(3) + ')';
      ctx.beginPath(); ctx.arc(o.x, o.y, o.r * o.life, 0, 6.283); ctx.fill();
      busy = true;
    }

    // 波纹
    for (i = rings.length - 1; i >= 0; i--) {
      o = rings[i];
      o.r += (o.max - o.r) * 0.16 * dt + 0.6;
      o.life -= o.decay * dt;
      if (o.life <= 0) { rings.splice(i, 1); continue; }
      ctx.strokeStyle = 'rgba(' + o.col + ',' + (o.life * 0.7).toFixed(3) + ')';
      ctx.lineWidth = o.w * o.life + 0.4;
      ctx.beginPath(); ctx.arc(o.x, o.y, o.r, 0, 6.283); ctx.stroke();
      busy = true;
    }

    // 火花
    for (i = sparks.length - 1; i >= 0; i--) {
      o = sparks[i];
      if (!o.flash) {
        o.x += o.vx * dt; o.y += o.vy * dt;
        o.vx *= 0.94; o.vy = o.vy * 0.94 + 0.045 * dt;
      }
      o.life -= o.decay * dt;
      if (o.life <= 0) { sparks.splice(i, 1); continue; }
      if (o.flash) {
        var fg = ctx.createRadialGradient(o.x, o.y, 0, o.x, o.y, o.r * 3.2);
        fg.addColorStop(0, 'rgba(255,255,255,' + (o.life * 0.55).toFixed(3) + ')');
        fg.addColorStop(1, 'rgba(' + CYAN + ',0)');
        ctx.fillStyle = fg;
        ctx.beginPath(); ctx.arc(o.x, o.y, o.r * 3.2, 0, 6.283); ctx.fill();
      } else {
        ctx.fillStyle = 'rgba(' + o.col + ',' + (o.life * 0.9).toFixed(3) + ')';
        ctx.beginPath(); ctx.arc(o.x, o.y, o.r * (0.4 + o.life * 0.6), 0, 6.283); ctx.fill();
      }
      busy = true;
    }

    if (busy || rings.length || sparks.length || trail.length) {
      raf = requestAnimationFrame(frame);
    } else {
      raf = 0;
      ctx.clearRect(0, 0, W, H);
    }
  }

  window.addEventListener('resize', resize, { passive: true });

  window.addEventListener('pointermove', function (e) {
    if (e.pointerType && e.pointerType !== 'mouse' && e.pointerType !== 'pen') return;
    ptr.tx = e.clientX; ptr.ty = e.clientY;
    if (!ptr.active) { ptr.x = ptr.tx; ptr.y = ptr.ty; ptr.active = true; }
    var now = performance.now();
    if (now - (ptr.lastTrail || 0) > 26) {
      ptr.lastTrail = now;
      trail.push({ x: e.clientX, y: e.clientY, r: 2.4 + Math.random() * 1.4, life: 1 });
      if (trail.length > 26) trail.shift();
    }
    kick();
  }, { passive: true });

  window.addEventListener('pointerleave', function () { ptr.active = false; }, { passive: true });
  window.addEventListener('blur', function () { ptr.active = false; });

  window.addEventListener('pointerdown', function (e) {
    var t = e.target && e.target.closest ? e.target : null;
    var strong = !!(t && t.closest('a,button,.btn,.card,.pool-card,.community-card,summary,input,select,textarea,[role="button"]'));
    burst(e.clientX, e.clientY, strong);
    // 点击时让指针光晕也亮一下
    ptr.x = e.clientX; ptr.y = e.clientY; ptr.tx = e.clientX; ptr.ty = e.clientY; ptr.active = true;
    kick();
  }, { passive: true });

  document.addEventListener('visibilitychange', function () {
    if (document.hidden && raf) { cancelAnimationFrame(raf); raf = 0; }
  });

  resize();
})();
