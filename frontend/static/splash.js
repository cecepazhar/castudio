// CAStudio splash card, ported from caframework. See splash.html.
(function () {
  var q = new URLSearchParams(location.search);
  var root = document.documentElement;
  var $ = function (id) { return document.getElementById(id); };

  // Tema & bahasa: localStorage dipakai bersama dengan jendela utama (origin sama).
  var lang = 'id';
  try {
    if (localStorage.getItem('castudio-theme') === 'light') root.classList.add('light');
    lang = (localStorage.getItem('castudio_locale') || 'id').slice(0, 2);
  } catch (e) {}
  var id = lang === 'id';
  root.lang = id ? 'id' : 'en';

  var brand = q.get('brand');
  if (brand && /^#[0-9a-fA-F]{6}$/.test(brand)) root.style.setProperty('--brand', brand);
  var radius = parseInt(q.get('radius') || '', 10);
  if (radius >= 0) root.style.setProperty('--radius', radius + 'px');
  var pad = parseInt(q.get('pad') || '', 10);
  if (pad >= 0) root.style.setProperty('--pad', pad + 'px');

  var name = q.get('name') || document.title;
  var version = q.get('version') || '';
  $('name').textContent = name;
  $('tag').textContent = q.get('tagline') || '';
  $('ver').textContent = version ? 'v' + version.replace(/^v/, '') : '';
  // "by <name>" on one line, the title and year under it.
  var by = q.get('by') || '';
  var role = q.get('role') || '';
  if (by) { $('by').textContent = 'by '; var b = document.createElement('b'); b.textContent = by; $('by').appendChild(b); }
  $('by2').textContent = role;
  $('card').setAttribute('aria-label', name + (version ? ' v' + version : ''));
  $('step').textContent = id ? 'Memulai…' : 'Starting…';


  var pct = 0;
  var finished = false;
  function set(p) {
    pct = Math.max(pct, Math.min(100, p));
    $('bar').style.width = pct + '%';
    $('pct').textContent = Math.round(pct) + '%';
  }
  // Maju pelan sampai 90% sambil menunggu langkah sungguhan.
  var timer = setInterval(function () {
    if (pct < 90) set(pct + Math.max(0.35, (90 - pct) * 0.035));
  }, 60);

  window.cafSplash = {
    step: function (text, p) {
      if (finished) return;
      if (text) $('step').textContent = text;
      if (typeof p === 'number') set(p);
    },
    done: function () {
      if (finished) return;
      finished = true;
      clearInterval(timer);
      set(100);
      $('step').textContent = id ? 'Siap' : 'Ready';
      setTimeout(function () { $('card').classList.add('out'); }, 60);
    }
  };
})();
