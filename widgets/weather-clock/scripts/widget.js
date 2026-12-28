// iCUE looks for this exact global assignment.
icueEvents = {
  onICUEInitialized: function () { WeatherClock.settings(); },
  onDataUpdated: function () { WeatherClock.settings(); }
};

var WeatherClock = (function () {
  'use strict';

  const SLOTS = [
    [840, 344], [840, 696], [1688, 696], [2536, 696],
    [696, 416], [696, 840], [696, 1688], [696, 2536]
  ];
  const CACHE_KEY = 'weather-clock-cache-v1';
  const PREF_KEY = 'weather-clock-prefs-v1';
  const REFRESH_MS = 15 * 60 * 1000;
  const PREVIEW_MODES = ['clear-day', 'cloudy', 'rain', 'storm', 'snow', 'fog', 'clear-night'];

  const WMO = {
    0: ['Clear Sky', 'clear'],
    1: ['Mainly Clear', 'clear'],
    2: ['Partly Cloudy', 'cloudy'],
    3: ['Overcast', 'cloudy'],
    45: ['Fog', 'fog'],
    48: ['Rime Fog', 'fog'],
    51: ['Light Drizzle', 'rain'],
    53: ['Drizzle', 'rain'],
    55: ['Dense Drizzle', 'rain'],
    56: ['Freezing Drizzle', 'rain'],
    57: ['Freezing Drizzle', 'rain'],
    61: ['Light Rain', 'rain'],
    63: ['Moderate Rain', 'rain'],
    65: ['Heavy Rain', 'rain'],
    66: ['Freezing Rain', 'rain'],
    67: ['Heavy Frz Rain', 'rain'],
    71: ['Light Snow', 'snow'],
    73: ['Snow', 'snow'],
    75: ['Heavy Snow', 'snow'],
    77: ['Snow Grains', 'snow'],
    80: ['Rain Showers', 'rain'],
    81: ['Heavy Showers', 'rain'],
    82: ['Violent Showers', 'storm'],
    85: ['Snow Showers', 'snow'],
    86: ['Heavy Snow', 'snow'],
    95: ['Thunderstorm', 'storm'],
    96: ['T-Storm Hail', 'storm'],
    99: ['Severe Storm', 'storm']
  };

  const GLYPH_MINI = {
    'clear-day': '☀',
    'clear-night': '☾',
    'cloudy': '≈',
    'fog': '≡',
    'rain': '///',
    'storm': '⚡',
    'snow': '*'
  };

  const root = document.getElementById('root');
  const app = document.getElementById('app');
  const over = document.getElementById('over');

  let opts = {
    city: '',
    tempUnit: 'c',
    skyEffect: 'auto',
    clockFormat: '24h',
    showSeconds: true,
    zones: []
  };
  let localPrefs = {};
  try { localPrefs = JSON.parse(localStorage.getItem(PREF_KEY) || '{}') || {}; } catch { localPrefs = {}; }

  let weather = null;
  let weatherStatus = 'loading';
  let weatherError = '';
  let lastCityKey = null;
  let lastIcueUnit = null, lastIcueFormat = null;
  let fetching = false;
  let retryTimer = 0;
  let viewMode = localPrefs.viewMode === 'daily' ? 'daily' : 'hourly';
  let previewIdx = -1;
  let previewTimer = 0;
  let toast = '', toastTimer = 0;
  let scale = 1, VW = 0, VH = 0, size = 'medium';
  let animFrame = 0;
  let lastLayoutKey = '';

  try {
    const saved = JSON.parse(localStorage.getItem(CACHE_KEY) || 'null');
    if (saved && saved.current && saved.place) {
      weather = saved;
      weatherStatus = 'ready';
    }
  } catch { /* ignore */ }

  /* ---------- iCUE settings ---------- */
  function readProp(name, fallback) {
    try {
      const v = Function('return typeof ' + name + ' === "undefined" ? undefined : ' + name)();
      return v === undefined || v === null ? fallback : v;
    } catch { return fallback; }
  }

  function parseZoneEntry(raw) {
    const s = String(raw || '').trim();
    if (!s) return null;
    const parts = s.split('|').map((x) => x.trim());
    const tz = parts.length > 1 ? parts[1] : parts[0];
    let label = parts.length > 1 ? parts[0] : '';
    try {
      new Intl.DateTimeFormat('en-US', { timeZone: tz }).format(new Date());
    } catch {
      return null;
    }
    if (!label) label = tz.includes('/') ? tz.split('/').pop().replace(/_/g, ' ') : tz;
    return { tz, label };
  }

  function settings() {
    const rawZones = [
      readProp('tz1', 'Asia/Tokyo'),
      readProp('tz2', 'Europe/London'),
      readProp('tz3', 'America/New_York'),
      readProp('tz4', '')
    ];
    const parsedZones = rawZones.map(parseZoneEntry).filter(Boolean);
    const nextCity = String(readProp('city', '') || '').trim();
    const nextUnit = String(readProp('tempUnit', 'c') || 'c').toLowerCase() === 'f' ? 'f' : 'c';
    const nextFormat = String(readProp('clockFormat', '24h') || '24h').toLowerCase() === '12h' ? '12h' : '24h';

    if (lastIcueUnit !== null && lastIcueUnit !== nextUnit) { delete localPrefs.tempUnit; savePrefs(); }
    if (lastIcueFormat !== null && lastIcueFormat !== nextFormat) { delete localPrefs.clockFormat; savePrefs(); }
    lastIcueUnit = nextUnit;
    lastIcueFormat = nextFormat;

    opts = {
      city: nextCity,
      tempUnit: localPrefs.tempUnit || nextUnit,
      skyEffect: String(readProp('skyEffect', 'auto') || 'auto'),
      clockFormat: localPrefs.clockFormat || nextFormat,
      showSeconds: readProp('showSeconds', true) !== false,
      zones: parsedZones.length ? parsedZones : [
        { tz: 'Asia/Tokyo', label: 'Tokyo' },
        { tz: 'Europe/London', label: 'London' },
        { tz: 'America/New_York', label: 'New York' }
      ]
    };

    const cityKey = opts.city.toLowerCase();
    render();
    if (lastCityKey !== cityKey) {
      lastCityKey = cityKey;
      fetchWeather(false);
    }
  }

  function savePrefs() {
    try { localStorage.setItem(PREF_KEY, JSON.stringify(localPrefs)); } catch { /* ignore */ }
  }

  function say(msg) {
    toast = msg;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toast = ''; renderOver(); }, 2000);
    renderOver();
  }

  /* ---------- weather helpers ---------- */
  function wmoInfo(code, isDay) {
    const entry = WMO[code] || ['Clear', 'clear'];
    let mode = entry[1];
    if (mode === 'clear') mode = isDay ? 'clear-day' : 'clear-night';
    return { label: entry[0], mode };
  }

  function activeSkyMode() {
    if (previewIdx >= 0) return PREVIEW_MODES[previewIdx];
    if (opts.skyEffect && opts.skyEffect !== 'auto') return opts.skyEffect;
    if (weather && weather.current) return wmoInfo(weather.current.weather_code, !!weather.current.is_day).mode;
    const hr = new Date().getHours();
    return hr >= 6 && hr < 18 ? 'clear-day' : 'clear-night';
  }

  function isDayNow() {
    if (previewIdx >= 0) return PREVIEW_MODES[previewIdx] !== 'clear-night';
    if (opts.skyEffect === 'clear-night') return false;
    if (opts.skyEffect === 'clear-day') return true;
    if (weather && weather.current) return !!weather.current.is_day;
    const hr = new Date().getHours();
    return hr >= 6 && hr < 18;
  }

  function fmtTemp(c) {
    if (c == null || Number.isNaN(c)) return '--';
    const v = opts.tempUnit === 'f' ? (c * 9 / 5 + 32) : c;
    return Math.round(v) + '°';
  }

  function fmtWind(kmh) {
    if (kmh == null || Number.isNaN(kmh)) return '--';
    return opts.tempUnit === 'f' ? Math.round(kmh * 0.621371) + ' MPH' : Math.round(kmh) + ' KM/H';
  }

  function fmtClockShort(iso) {
    if (!iso) return '--:--';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '--:--';
    return d.toLocaleTimeString('en-US', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: opts.clockFormat === '12h'
    }).replace(/\s/g, '');
  }

  /* ---------- weather API ---------- */
  async function resolveLocation(cityName) {
    if (cityName) {
      const url = 'https://geocoding-api.open-meteo.com/v1/search?name=' + encodeURIComponent(cityName) + '&count=1&language=en&format=json';
      const r = await fetch(url, { signal: AbortSignal.timeout(8000), cache: 'no-store' });
      if (!r.ok) throw new Error('City lookup failed (' + r.status + ')');
      const d = await r.json();
      if (!d.results || !d.results.length) throw new Error('City not found: ' + cityName);
      const hit = d.results[0];
      return { lat: hit.latitude, lon: hit.longitude, name: hit.name, region: hit.country_code || hit.country || '' };
    }
    try {
      const r = await fetch('https://get.geojs.io/v1/ip/geo.json', { signal: AbortSignal.timeout(6000), cache: 'no-store' });
      if (r.ok) {
        const g = await r.json();
        const lat = Number(g.latitude), lon = Number(g.longitude);
        if (Number.isFinite(lat) && Number.isFinite(lon)) {
          return { lat, lon, name: g.city || g.region || 'Local', region: g.country_code || '' };
        }
      }
    } catch { /* fallback */ }

    if (weather && weather.place && weather.place.lat != null) return weather.place;
    return { lat: 10.3157, lon: 123.8854, name: 'Cebu City', region: 'PH' };
  }

  async function fetchWeather(manual) {
    if (fetching) return;
    fetching = true;
    if (!weather) { weatherStatus = 'loading'; render(); }
    if (manual) say('Syncing sky...');
    try {
      const place = await resolveLocation(opts.city);
      const url = 'https://api.open-meteo.com/v1/forecast'
        + '?latitude=' + place.lat
        + '&longitude=' + place.lon
        + '&current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,precipitation,weather_code,wind_speed_10m'
        + '&hourly=temperature_2m,precipitation_probability,weather_code,is_day'
        + '&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,precipitation_probability_max,uv_index_max'
        + '&forecast_days=6&timezone=auto';
      const r = await fetch(url, { signal: AbortSignal.timeout(10000), cache: 'no-store' });
      if (!r.ok) throw new Error('Weather API HTTP ' + r.status);
      const data = await r.json();
      weather = {
        place,
        fetchedAt: Date.now(),
        timezone: data.timezone || '',
        current: data.current,
        hourly: data.hourly,
        daily: data.daily
      };
      weatherStatus = 'ready';
      weatherError = '';
      clearTimeout(retryTimer);
      retryTimer = 0;
      try { localStorage.setItem(CACHE_KEY, JSON.stringify(weather)); } catch { /* ignore */ }
      if (manual) say('Updated · ' + place.name);
    } catch (err) {
      const rawErr = err && err.message ? err.message : '';
      weatherError = /failed to fetch|networkerror|load failed/i.test(rawErr)
        ? 'Allow open-meteo.com in iCUE widget permissions'
        : (rawErr || 'Weather unavailable');
      if (!weather) {
        weatherStatus = 'error';
        clearTimeout(retryTimer);
        retryTimer = setTimeout(() => { if (!document.hidden) fetchWeather(false); }, 5000);
      }
      if (manual) say('Check iCUE permissions');
    } finally {
      fetching = false;
      render();
    }
  }

  /* ---------- clock & timezone formatting ---------- */
  function tzOffsetMinutes(tz, date) {
    const fmt = new Intl.DateTimeFormat('en-US', {
      timeZone: tz,
      year: 'numeric', month: '2-digit', day: '2-digit',
      hour: '2-digit', minute: '2-digit', hourCycle: 'h23'
    });
    const parts = {};
    for (const p of fmt.formatToParts(date)) parts[p.type] = p.value;
    const asUtc = Date.UTC(+parts.year, +parts.month - 1, +parts.day, +parts.hour, +parts.minute);
    return Math.round((asUtc - date.getTime()) / 60000);
  }

  function formatLocalClock(now) {
    const h24 = now.getHours();
    const h = opts.clockFormat === '12h' ? ((h24 % 12) || 12) : h24;
    const hh = String(h).padStart(2, '0');
    const mm = String(now.getMinutes()).padStart(2, '0');
    const ss = String(now.getSeconds()).padStart(2, '0');
    const ampm = opts.clockFormat === '12h' ? (h24 >= 12 ? 'PM' : 'AM') : '';
    const weekday = now.toLocaleDateString('en-US', { weekday: 'short' }).toUpperCase();
    const day = String(now.getDate()).padStart(2, '0');
    const month = now.toLocaleDateString('en-US', { month: 'short' }).toUpperCase();
    const year = now.getFullYear();
    return { hhmm: hh + ':' + mm, ss, ampm, dateStr: weekday + ' ' + day + ' ' + month + ' ' + year };
  }

  function formatWorldZone(zone, now) {
    const fmt = new Intl.DateTimeFormat('en-US', {
      timeZone: zone.tz,
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: opts.clockFormat === '12h' ? 'h12' : 'h23'
    });
    const parts = {};
    for (const p of fmt.formatToParts(now)) parts[p.type] = p.value;
    const h24 = Number(new Intl.DateTimeFormat('en-US', { timeZone: zone.tz, hour: '2-digit', hourCycle: 'h23' }).format(now));
    const isDay = h24 >= 6 && h24 < 18;
    const timeStr = (parts.hour || '--') + ':' + (parts.minute || '--');
    const period = opts.clockFormat === '12h' ? (parts.dayPeriod || '').toUpperCase() : '';

    const localOff = -now.getTimezoneOffset();
    const targetOff = tzOffsetMinutes(zone.tz, now);
    const diffH = (targetOff - localOff) / 60;
    const diffStr = diffH === 0
      ? 'LOCAL'
      : (diffH > 0 ? '+' : '') + (Number.isInteger(diffH) ? diffH : diffH.toFixed(1)) + 'H';

    const localDay = now.toLocaleDateString('en-CA');
    const targetDay = now.toLocaleDateString('en-CA', { timeZone: zone.tz });
    const dayTag = targetDay === localDay ? '' : targetDay > localDay ? '+1D' : '-1D';

    return { label: zone.label, timeStr, period, isDay, diffStr, dayTag };
  }

  /* ---------- forecast slices ---------- */
  function nextHours(count) {
    if (!weather || !weather.hourly || !weather.hourly.time) return [];
    const h = weather.hourly;
    const now = Date.now();
    let start = 0;
    for (let i = 0; i < h.time.length; i++) {
      if (new Date(h.time[i]).getTime() >= now - 30 * 60 * 1000) { start = i; break; }
    }
    const out = [];
    for (let i = start; i < Math.min(h.time.length, start + count); i++) {
      const d = new Date(h.time[i]);
      const hr = d.getHours();
      const label = i === start
        ? 'NOW'
        : opts.clockFormat === '12h'
          ? (((hr % 12) || 12) + (hr >= 12 ? 'P' : 'A'))
          : (String(hr).padStart(2, '0') + 'H');
      const info = wmoInfo(h.weather_code[i], !!h.is_day[i]);
      out.push({
        label,
        temp: fmtTemp(h.temperature_2m[i]),
        rain: Math.round(h.precipitation_probability[i] || 0),
        glyph: GLYPH_MINI[info.mode] || '·',
        mode: info.mode
      });
    }
    return out;
  }

  function nextDays(count) {
    if (!weather || !weather.daily || !weather.daily.time) return [];
    const d = weather.daily;
    const out = [];
    let minAll = Infinity, maxAll = -Infinity;
    const n = Math.min(d.time.length, count);
    for (let i = 0; i < n; i++) {
      minAll = Math.min(minAll, d.temperature_2m_min[i]);
      maxAll = Math.max(maxAll, d.temperature_2m_max[i]);
    }
    const span = Math.max(1, maxAll - minAll);
    for (let i = 0; i < n; i++) {
      const dt = new Date(d.time[i] + 'T12:00:00');
      const dayLabel = i === 0 ? 'TODAY' : dt.toLocaleDateString('en-US', { weekday: 'short' }).toUpperCase();
      const info = wmoInfo(d.weather_code[i], true);
      const lo = d.temperature_2m_min[i], hi = d.temperature_2m_max[i];
      out.push({
        day: dayLabel,
        glyph: GLYPH_MINI[info.mode] || '·',
        rain: Math.round(d.precipitation_probability_max[i] || 0),
        lo: fmtTemp(lo),
        hi: fmtTemp(hi),
        leftPct: Math.round(((lo - minAll) / span) * 100),
        widthPct: Math.max(14, Math.round(((hi - lo) / span) * 100))
      });
    }
    return out;
  }

  /* ---------- markup helpers ---------- */
  const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => '&#' + c.charCodeAt(0) + ';');

  function rainMeterHtml(pct) {
    const filled = pct <= 0 ? 0 : Math.min(5, Math.max(1, Math.ceil(pct / 20)));
    let html = '<span class="rmeter" aria-hidden="true">';
    for (let k = 5; k >= 1; k--) {
      html += '<i class="' + (k <= filled ? (pct >= 50 ? 'hot' : 'on') : '') + '"></i>';
    }
    return html + '</span>';
  }

  function solarTrackHtml() {
    if (!weather || !weather.daily || !weather.daily.sunrise) return '';
    const d = weather.daily, c = weather.current;
    const sr = new Date(d.sunrise[0]).getTime();
    const ss = new Date(d.sunset[0]).getTime();
    const now = Date.now();
    const isDay = now >= sr && now <= ss;
    const pct = isDay
      ? Math.max(0, Math.min(100, ((now - sr) / Math.max(1, ss - sr)) * 100))
      : 0;
    const srStr = fmtClockShort(d.sunrise[0]);
    const ssStr = fmtClockShort(d.sunset[0]);
    const uv = d.uv_index_max && d.uv_index_max[0] != null ? d.uv_index_max[0].toFixed(1) : '--';
    const maxRain = d.precipitation_probability_max && d.precipitation_probability_max[0] != null ? Math.round(d.precipitation_probability_max[0]) + '%' : '--';

    return '<section class="hud-box solar-box">'
      + '<div class="solar-head"><span>SUNRISE ' + esc(srStr) + '</span><span class="solar-mid">' + (isDay ? 'DAYLIGHT' : 'NIGHT') + '</span><span>SUNSET ' + esc(ssStr) + '</span></div>'
      + '<div class="solar-track"><div class="solar-fill" style="width:' + pct.toFixed(1) + '%"></div>'
      + (isDay ? '<div class="solar-dot" style="left:' + pct.toFixed(1) + '%"></div>' : '')
      + '</div>'
      + '<div class="solar-stats">'
      + '<span>UV <b>' + esc(uv) + '</b></span>'
      + '<span>PEAK RAIN <b>' + esc(maxRain) + '</b></span>'
      + '<span>WIND <b>' + esc(fmtWind(c ? c.wind_speed_10m : null)) + '</b></span>'
      + '</div>'
      + '</section>';
  }

  function measure() {
    const W = window.innerWidth, H = window.innerHeight;
    scale = 1;
    if (W < 600 || H < 300) {
      const s = SLOTS.reduce((a, b) =>
        Math.abs(Math.log((W / H) * (b[1] / b[0]))) < Math.abs(Math.log((W / H) * (a[1] / a[0]))) ? b : a
      );
      scale = Math.min(W / s[0], H / s[1]) || 1;
    }
    VW = W / scale;
    VH = H / scale;
    root.style.width = VW + 'px';
    root.style.height = VH + 'px';
    root.style.transform = scale === 1 ? '' : 'scale(' + scale + ')';
    Sky.size(VW, VH);
    size = VH < 460 ? 'small' : VH > 1000 ? 'tall' : VW > 2100 ? 'xwide' : VW > 1300 ? 'wide' : 'medium';
  }

  function renderTopBar(now) {
    const ck = formatLocalClock(now);
    const skyMode = activeSkyMode();
    const place = weather && weather.place
      ? (weather.place.name + (weather.place.region ? ', ' + weather.place.region : ''))
      : (opts.city || 'AUTO LOCATION');
    const skyTag = previewIdx >= 0 ? 'DEMO:' + skyMode.toUpperCase() : skyMode.toUpperCase();

    return '<header class="topbar">'
      + '<span class="live-dot" aria-hidden="true"></span>'
      + '<span class="top-date cut" data-date>' + esc(ck.dateStr) + '</span>'
      + '<span class="top-sep">//</span>'
      + '<span class="top-place cut">' + esc(place.toUpperCase()) + '</span>'
      + '<div class="top-acts">'
      + '<button class="gbtn" type="button" data-do="format">' + opts.clockFormat.toUpperCase() + '</button>'
      + '<button class="gbtn" type="button" data-do="unit">°' + opts.tempUnit.toUpperCase() + '</button>'
      + '<button class="gbtn' + (previewIdx >= 0 ? ' on' : '') + '" type="button" data-do="preview">' + esc(skyTag) + '</button>'
      + '<button class="gbtn" type="button" data-do="refresh" aria-label="Refresh weather">&#8635;</button>'
      + '</div>'
      + '</header>';
  }

  function renderHeroClock(now) {
    const ck = formatLocalClock(now);
    const hasSide = opts.showSeconds || ck.ampm;
    return '<section class="clock-stage">'
      + '<div class="clock-poster-wrap">'
      + '<canvas class="poster-clock" data-poster-clock></canvas>'
      + (hasSide
        ? '<div class="clock-side">'
          + (opts.showSeconds ? '<span class="csec" data-sec>:' + ck.ss + '</span>' : '')
          + (ck.ampm ? '<span class="campm" data-ampm>' + ck.ampm + '</span>' : '')
          + '</div>'
        : '')
      + '</div>'
      + '</section>';
  }

  function renderHeroWeather(compact) {
    if (!weather || !weather.current) {
      const msg = weatherStatus === 'error' ? weatherError : 'Syncing Open-Meteo...';
      return '<section class="wx-stage">'
        + '<button class="wx-emb-btn" type="button" data-do="preview" aria-label="Preview weather animation"><canvas class="wx-emb" data-emblem></canvas></button>'
        + '<div class="wx-info">'
        + '<div class="wx-cond cut">' + esc(weatherStatus === 'error' ? 'PERMISSIONS NEEDED' : 'CONNECTING') + '</div>'
        + '<div class="wx-sub cut">' + esc(msg) + '</div>'
        + '</div>'
        + '</section>';
    }

    const c = weather.current;
    const d = weather.daily;
    const info = wmoInfo(c.weather_code, !!c.is_day);
    const hi = d && d.temperature_2m_max ? fmtTemp(d.temperature_2m_max[0]) : '--';
    const lo = d && d.temperature_2m_min ? fmtTemp(d.temperature_2m_min[0]) : '--';
    const curHr = nextHours(1)[0];
    const rainNow = curHr ? curHr.rain : 0;

    return '<section class="wx-stage">'
      + '<button class="wx-emb-btn" type="button" data-do="preview" title="Tap to cycle sky preview" aria-label="Preview weather animation"><canvas class="wx-emb" data-emblem></canvas></button>'
      + '<button class="wx-temp-btn" type="button" data-do="unit" aria-label="Toggle Celsius or Fahrenheit"><canvas class="poster-temp" data-poster-temp></canvas></button>'
      + '<div class="wx-info">'
      + '<div class="wx-cond cut">' + esc(info.label) + '</div>'
      + (compact
        ? '<div class="wx-sub cut">H ' + esc(hi) + ' · L ' + esc(lo) + ' · RAIN ' + rainNow + '%</div>'
        : '<div class="wx-sub cut">FEELS ' + esc(fmtTemp(c.apparent_temperature)) + ' · H ' + esc(hi) + ' / L ' + esc(lo) + '</div>'
          + '<div class="wx-metrics"><span>HUM <b>' + Math.round(c.relative_humidity_2m || 0) + '%</b></span><span>RAIN <b>' + rainNow + '%</b></span><span>WIND <b>' + esc(fmtWind(c.wind_speed_10m)) + '</b></span></div>')
      + '</div>'
      + '</section>';
  }

  function renderForecast(hourCount) {
    const showDaily = viewMode === 'daily' && size !== 'small';
    const toggle = size === 'small'
      ? ''
      : '<div class="seg" role="tablist">'
        + '<button type="button" class="' + (!showDaily ? 'on' : '') + '" data-view="hourly">HOURLY</button>'
        + '<button type="button" class="' + (showDaily ? 'on' : '') + '" data-view="daily">5-DAY</button>'
        + '</div>';

    if (!weather || !weather.hourly) {
      return '<section class="hud-box fc-box"><div class="subhead"><h2>Forecast</h2>' + toggle + '</div><div class="fc-empty">Waiting for forecast...</div></section>';
    }

    if (showDaily) {
      const days = nextDays(5);
      const rows = days.map((x) =>
        '<div class="drow">'
        + '<span class="dday">' + esc(x.day) + '</span>'
        + '<span class="dglyph">' + esc(x.glyph) + '</span>'
        + '<span class="drain' + (x.rain >= 30 ? ' wet' : '') + '">' + x.rain + '%</span>'
        + '<span class="dlo">' + esc(x.lo) + '</span>'
        + '<span class="dbar"><i style="left:' + x.leftPct + '%;width:' + x.widthPct + '%"></i></span>'
        + '<span class="dhi">' + esc(x.hi) + '</span>'
        + '</div>'
      ).join('');
      return '<section class="hud-box fc-box"><div class="subhead"><h2>5-Day Outlook</h2>' + toggle + '</div><div class="dlist">' + rows + '</div></section>';
    }

    const hrs = nextHours(hourCount);
    const colsHtml = hrs.map((h, idx) =>
      '<div class="hcol' + (idx === 0 ? ' now' : '') + (h.rain >= 40 ? ' wet' : '') + '">'
      + '<span class="hlbl">' + esc(h.label) + '</span>'
      + '<span class="hglyph">' + esc(h.glyph) + '</span>'
      + '<span class="htemp">' + esc(h.temp) + '</span>'
      + rainMeterHtml(h.rain)
      + '<span class="hrain">' + h.rain + '%</span>'
      + '</div>'
    ).join('');

    return '<section class="hud-box fc-box"><div class="subhead"><h2>Rain &amp; Hourly</h2>' + toggle + '</div><div class="hgrid" style="--hcols:' + hrs.length + '">' + colsHtml + '</div></section>';
  }

  function renderZones(now) {
    const list = opts.zones.slice(0, size === 'small' ? 3 : 4);
    const items = list.map((z, i) => {
      const w = formatWorldZone(z, now);
      return '<article class="zitem ' + (w.isDay ? 'day' : 'ngt') + '" data-z="' + i + '">'
        + '<div class="zhead">'
        + '<span class="zdot" aria-hidden="true">' + (w.isDay ? '●' : '○') + '</span>'
        + '<span class="zcity cut">' + esc(w.label) + '</span>'
        + '<span class="zoff" data-zmeta="' + i + '">' + esc(w.diffStr) + (w.dayTag ? ' <b>' + esc(w.dayTag) + '</b>' : '') + '</span>'
        + '</div>'
        + '<div class="ztime" data-ztime="' + i + '">' + esc(w.timeStr) + (w.period ? '<small>' + esc(w.period) + '</small>' : '') + '</div>'
        + '</article>';
    }).join('');

    return '<section class="hud-box zones-box">'
      + (size !== 'small' ? '<div class="subhead"><h2>World Zones</h2><span class="count">[' + list.length + ']</span></div>' : '')
      + '<div class="zgrid" style="--zcols:' + list.length + '">' + items + '</div>'
      + '</section>';
  }

  function renderOver() {
    const html = toast ? '<div class="toast cut" role="status">' + esc(toast) + '</div>' : '';
    if (over.shown !== html) { over.innerHTML = html; over.shown = html; }
  }

  function paintPosters(now) {
    const ck = formatLocalClock(now);
    const clockCv = app.querySelector('[data-poster-clock]');
    if (clockCv) Poster.drawText(clockCv, ck.hhmm, 'left');

    const tempCv = app.querySelector('[data-poster-temp]');
    if (tempCv && weather && weather.current) {
      Poster.drawText(tempCv, fmtTemp(weather.current.temperature_2m), 'center');
    }

    const embCv = app.querySelector('[data-emblem]');
    if (embCv) Poster.drawEmblem(embCv, activeSkyMode(), animFrame);
  }

  function render() {
    measure();
    const now = new Date();
    app.className = size + (VW < 760 ? ' narrow' : '');

    let bodyHtml = '';
    if (size === 'small') {
      bodyHtml = '<div class="small-body">'
        + '<div class="col-left">' + renderHeroClock(now) + renderZones(now) + '</div>'
        + '<div class="col-right">' + renderHeroWeather(true) + renderForecast(4) + '</div>'
        + '</div>';
    } else if (size === 'medium') {
      bodyHtml = '<div class="med-hero">' + renderHeroClock(now) + renderHeroWeather(false) + '</div>'
        + renderForecast(5)
        + renderZones(now);
    } else if (size === 'wide' || size === 'xwide') {
      const hrs = size === 'xwide' ? 8 : 6;
      bodyHtml = '<div class="wide-body">'
        + '<div class="main-col">'
        + '<div class="hero-band">' + renderHeroClock(now) + renderHeroWeather(false) + '</div>'
        + renderForecast(hrs)
        + '</div>'
        + '<aside class="side-col">'
        + renderZones(now)
        + solarTrackHtml()
        + '</aside>'
        + '</div>';
    } else {
      bodyHtml = renderHeroClock(now)
        + renderHeroWeather(false)
        + solarTrackHtml()
        + renderForecast(5)
        + renderZones(now);
    }

    const html = renderTopBar(now) + bodyHtml;
    const layoutKey = size + '|' + viewMode + '|' + opts.tempUnit + '|' + opts.clockFormat + '|' + opts.showSeconds + '|' + previewIdx + '|' + weatherStatus + '|' + (weather ? weather.fetchedAt : 0) + '|' + opts.zones.map((z) => z.tz).join(',');
    if (lastLayoutKey !== layoutKey || !app.innerHTML) {
      app.innerHTML = html;
      lastLayoutKey = layoutKey;
      paintPosters(now);
    } else {
      tickClockDom(now);
    }
    renderOver();
  }

  function tickClockDom(now) {
    const ck = formatLocalClock(now);
    const clockCv = app.querySelector('[data-poster-clock]');
    if (clockCv) Poster.drawText(clockCv, ck.hhmm, 'left');

    const secEl = app.querySelector('[data-sec]');
    if (secEl && secEl.textContent !== ':' + ck.ss) secEl.textContent = ':' + ck.ss;

    const ampmEl = app.querySelector('[data-ampm]');
    if (ampmEl && ampmEl.textContent !== ck.ampm) ampmEl.textContent = ck.ampm;

    const dt = app.querySelector('[data-date]');
    if (dt && dt.textContent !== ck.dateStr) dt.textContent = ck.dateStr;

    const list = opts.zones.slice(0, size === 'small' ? 3 : 4);
    for (let i = 0; i < list.length; i++) {
      const w = formatWorldZone(list[i], now);
      const tEl = app.querySelector('[data-ztime="' + i + '"]');
      const mEl = app.querySelector('[data-zmeta="' + i + '"]');
      if (tEl) {
        const wantT = esc(w.timeStr) + (w.period ? '<small>' + esc(w.period) + '</small>' : '');
        if (tEl.innerHTML !== wantT) tEl.innerHTML = wantT;
      }
      if (mEl) {
        const wantM = esc(w.diffStr) + (w.dayTag ? ' <b>' + esc(w.dayTag) + '</b>' : '');
        if (mEl.innerHTML !== wantM) mEl.innerHTML = wantM;
      }
    }
  }

  /* ---------- interactions ---------- */
  root.addEventListener('click', (e) => {
    const btn = e.target.closest('button');
    if (!btn) return;
    const d = btn.dataset;
    if (d.view) {
      viewMode = d.view;
      localPrefs.viewMode = viewMode;
      savePrefs();
      render();
    } else if (d.do === 'unit') {
      opts.tempUnit = opts.tempUnit === 'c' ? 'f' : 'c';
      localPrefs.tempUnit = opts.tempUnit;
      savePrefs();
      say('Units · °' + opts.tempUnit.toUpperCase());
      render();
    } else if (d.do === 'format') {
      opts.clockFormat = opts.clockFormat === '24h' ? '12h' : '24h';
      localPrefs.clockFormat = opts.clockFormat;
      savePrefs();
      say('Clock · ' + opts.clockFormat.toUpperCase());
      render();
    } else if (d.do === 'refresh') {
      fetchWeather(true);
    } else if (d.do === 'preview') {
      previewIdx = (previewIdx + 1) % (PREVIEW_MODES.length + 1);
      if (previewIdx === PREVIEW_MODES.length) {
        previewIdx = -1;
        clearTimeout(previewTimer);
        say('Sky · Live Weather');
      } else {
        clearTimeout(previewTimer);
        previewTimer = setTimeout(() => { previewIdx = -1; render(); }, 14000);
        say('Sky Preview · ' + PREVIEW_MODES[previewIdx].toUpperCase());
      }
      render();
    }
  });

  /* ---------- continuous 5 FPS sky + 1s clock + 15m weather ---------- */
  const still = window.matchMedia('(prefers-reduced-motion: reduce)');
  let emblemTick = 0;

  setInterval(() => {
    if (document.hidden) return;
    const mode = activeSkyMode();
    Sky.draw(still.matches ? 0 : 0.2, mode, isDayNow());
    if (!still.matches && (++emblemTick % 3 === 0)) {
      animFrame++;
      const embCv = app.querySelector('[data-emblem]');
      if (embCv) Poster.drawEmblem(embCv, mode, animFrame);
    }
  }, 200);

  setInterval(() => {
    if (!document.hidden) tickClockDom(new Date());
  }, 1000);

  setInterval(() => {
    if (!document.hidden) fetchWeather(false);
  }, REFRESH_MS);

  window.addEventListener('resize', () => { lastLayoutKey = ''; render(); });

  document.title = 'Weather & Clock';
  setTimeout(() => { settings(); }, 0);
  return { settings };
})();

if (typeof iCUE_initialized !== 'undefined' && iCUE_initialized) WeatherClock.settings();
