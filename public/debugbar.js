/* Laravel Go / Laravel Rust Debugbar, by crenspire. MIT License.
 *
 * The server injects this script into each HTML page it records:
 *
 *   <script src="/vendor/debugbar/debugbar.js" data-debugbar-id="…" data-debugbar-base="/_debugbar"
 *           data-debugbar-css="/vendor/debugbar/debugbar.css" defer></script>
 *
 * It draws the toolbar in a shadow root, loads the request's data from the server, and follows the
 * page's fetch and XMLHttpRequest calls (Inertia visits included) through their X-Debugbar-Id
 * response header.
 */
(() => {
    'use strict';

    if (window.LaravelDebugbar) {
        return;
    }
    const script = document.currentScript || document.querySelector('script[data-debugbar-id]');
    if (!script) {
        return;
    }

    const BASE = (script.dataset.debugbarBase || '/_debugbar').replace(/\/+$/, '');
    const CSS = script.dataset.debugbarCss || script.src.replace(/\.js(\?.*)?$/, '.css$1');
    const FIRST = script.dataset.debugbarId;
    const STORAGE_KEY = 'laravel-debugbar';
    const HEADER = 'x-debugbar-id';

    // State

    const saved = readStorage();
    const state = {
        open: saved.open === true,
        minimized: saved.minimized === true,
        tab: saved.tab || 'messages',
        height: clamp(saved.height || 340, 140, Math.max(200, window.innerHeight - 80)),
        follow: saved.follow !== false,
        current: FIRST,
        history: [],
        snapshots: new Map(),
        missing: new Set(),
        unseen: 0,
        menu: false,
        search: '',
        levels: new Set(),
        queryFilter: 'all',
        mailIndex: 0,
        mailView: 'html',
        dark: false,
        toast: '',
    };

    function readStorage() {
        try {
            return JSON.parse(localStorage.getItem(STORAGE_KEY) || '{}') || {};
        } catch {
            return {};
        }
    }

    function persist() {
        try {
            localStorage.setItem(
                STORAGE_KEY,
                JSON.stringify({
                    open: state.open,
                    minimized: state.minimized,
                    tab: state.tab,
                    height: state.height,
                    follow: state.follow,
                }),
            );
        } catch {
            // Storage can be full or blocked; the toolbar works without it.
        }
    }

    // Formatting

    function esc(value) {
        return String(value ?? '')
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
            .replace(/"/g, '&quot;')
            .replace(/'/g, '&#39;');
    }

    function clamp(value, min, max) {
        return Math.min(Math.max(value, min), max);
    }

    function ms(value) {
        const n = Number(value) || 0;
        if (n >= 1000) {
            return (n / 1000).toFixed(n >= 10000 ? 1 : 2) + 's';
        }
        if (n >= 100) {
            return Math.round(n) + 'ms';
        }
        if (n >= 10) {
            return n.toFixed(1) + 'ms';
        }
        return n.toFixed(2) + 'ms';
    }

    function bytes(value) {
        const n = Number(value);
        if (!Number.isFinite(n)) {
            return '';
        }
        if (n < 1024) {
            return n + ' B';
        }
        if (n < 1024 * 1024) {
            return (n / 1024).toFixed(1) + ' KB';
        }
        return (n / 1024 / 1024).toFixed(1) + ' MB';
    }

    function ago(iso) {
        const then = Date.parse(iso);
        if (!then) {
            return '';
        }
        const seconds = Math.max(0, Math.round((Date.now() - then) / 1000));
        if (seconds < 5) {
            return 'just now';
        }
        if (seconds < 60) {
            return seconds + 's ago';
        }
        if (seconds < 3600) {
            return Math.round(seconds / 60) + 'm ago';
        }
        return new Date(then).toLocaleTimeString();
    }

    function plural(n, word) {
        return n + ' ' + word + (n === 1 ? '' : 's');
    }

    function size(value) {
        try {
            return new Blob([JSON.stringify(value) ?? '']).size;
        } catch {
            return 0;
        }
    }

    function statusClass(status) {
        return 'db-status-' + String(status || 200).charAt(0);
    }

    function isEmpty(value) {
        return value == null || (typeof value === 'object' && Object.keys(value).length === 0);
    }

    function matches(...parts) {
        if (!state.search) {
            return true;
        }
        const needle = state.search.toLowerCase();
        return parts.some((part) => {
            if (part == null) {
                return false;
            }
            const text = typeof part === 'string' ? part : JSON.stringify(part);
            return text.toLowerCase().includes(needle);
        });
    }

    // Icons (Lucide, ISC License)

    const ICONS = {
        bug: '<path d="m8 2 1.88 1.88"/><path d="M14.12 3.88 16 2"/><path d="M9 7.13v-1a3.003 3.003 0 1 1 6 0v1"/><path d="M12 20c-3.3 0-6-2.7-6-6v-3a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v3c0 3.3-2.7 6-6 6"/><path d="M12 20v-9"/><path d="M6.53 9C4.6 8.8 3 7.1 3 5"/><path d="M6 13H2"/><path d="M3 21c0-2.1 1.7-3.9 3.8-4"/><path d="M20.97 5c0 2.1-1.6 3.8-3.5 4"/><path d="M22 13h-4"/><path d="M17.2 17c2.1.1 3.8 1.9 3.8 4"/>',
        clock: '<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>',
        database: '<ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M3 5V19A9 3 0 0 0 21 19V5"/><path d="M3 12A9 3 0 0 0 21 12"/>',
        memory: '<path d="M6 19v-3"/><path d="M10 19v-3"/><path d="M14 19v-3"/><path d="M18 19v-3"/><path d="M8 11V9"/><path d="M16 11V9"/><path d="M12 11V9"/><path d="M2 15h20"/><path d="M2 7a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v1.1a2 2 0 0 0 0 3.837V17a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-5.1a2 2 0 0 0 0-3.837Z"/>',
        chevronDown: '<path d="m6 9 6 6 6-6"/>',
        chevronUp: '<path d="m18 15-6-6-6 6"/>',
        x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
        minus: '<path d="M5 12h14"/>',
        search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
        copy: '<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
        refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
        alert: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
        external: '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
    };

    function icon(name) {
        return '<svg viewBox="0 0 24 24" aria-hidden="true">' + (ICONS[name] || '') + '</svg>';
    }

    // Rendering helpers

    function badge(text, tone = '') {
        return `<span class="db-badge ${tone}">${esc(text)}</span>`;
    }

    function empty(title, hint = '') {
        return `<div class="db-empty"><strong>${esc(title)}</strong>${hint ? `<span>${hint}</span>` : ''}</div>`;
    }

    function json(value, depth = 0, key = null) {
        const label = key == null ? '' : `<span class="key">${esc(key)}</span>: `;
        if (value === null || value === undefined) {
            return `<div>${label}<span class="null">null</span></div>`;
        }
        if (typeof value === 'string') {
            return `<div>${label}<span class="str">"${esc(value)}"</span></div>`;
        }
        if (typeof value === 'number') {
            return `<div>${label}<span class="num">${value}</span></div>`;
        }
        if (typeof value === 'boolean') {
            return `<div>${label}<span class="bool">${value}</span></div>`;
        }
        const array = Array.isArray(value);
        const entries = array ? value.map((item, index) => [index, item]) : Object.entries(value);
        const open = array ? '[' : '{';
        const close = array ? ']' : '}';
        if (entries.length === 0) {
            return `<div>${label}<span class="hint">${open}${close}</span></div>`;
        }
        const hint = array ? plural(entries.length, 'item') : plural(entries.length, 'key');
        const children = entries.map(([childKey, child]) => json(child, depth + 1, childKey)).join('');
        return `<details ${depth < 1 ? 'open' : ''}><summary>${label}<span class="hint">${open} ${hint} ${close}</span></summary><div class="nest">${children}</div></details>`;
    }

    function tree(value) {
        return `<div class="db-json">${json(value)}</div>`;
    }

    function cell(value) {
        if (value === null || value === undefined || value === '') {
            return '<span class="db-muted">—</span>';
        }
        if (typeof value === 'object') {
            return tree(value);
        }
        if (typeof value === 'boolean') {
            return value ? 'Yes' : 'No';
        }
        return esc(value);
    }

    function kv(object, options = {}) {
        const rows = Object.entries(object || {})
            .filter(([key, value]) => matches(key, value))
            .map(([key, value]) => `<tr><th class="${options.mono ? 'mono' : ''}">${esc(key)}</th><td class="${options.monoValues ? 'mono' : ''}">${cell(value)}</td></tr>`)
            .join('');
        if (!rows) {
            return `<div class="db-empty">${esc(options.empty || 'Nothing here')}</div>`;
        }
        return `<table class="db-kv">${rows}</table>`;
    }

    function section(title, body, extra = '') {
        return `<div class="db-section db-flex"><span>${esc(title)}</span><span class="db-spacer"></span>${extra}</div>${body}`;
    }

    const SQL_KEYWORDS = /\b(select|from|where|and|or|not|in|is|null|insert|into|values|update|set|delete|join|left|right|inner|outer|cross|on|as|order|group|by|having|limit|offset|distinct|count|sum|avg|min|max|case|when|then|else|end|exists|between|like|ilike|union|all|returning|desc|asc|create|table|alter|drop|index|primary|key|default|begin|commit|rollback|with|over|partition|coalesce|true|false)\b/gi;

    function sql(text) {
        const tokens = [];
        let escaped = esc(text).replace(/'(?:[^']|'')*'/g, (match) => {
            tokens.push(`<span class="s">${match}</span>`);
            return `\u0000${tokens.length - 1}\u0000`;
        });
        escaped = escaped
            .replace(SQL_KEYWORDS, (match) => `<span class="k">${match.toUpperCase()}</span>`)
            .replace(/(\$\d+|\?|\b\d+(?:\.\d+)?\b)/g, (match) => `<span class="n">${match}</span>`);
        return escaped.replace(/\u0000(\d+)\u0000/g, (_, index) => tokens[Number(index)]);
    }

    function editorLink(snapshot, location) {
        if (!location) {
            return '';
        }
        const text = esc(location);
        const editor = snapshot.editor;
        const match = /^(.*?):(\d+)(?::\d+)?$/.exec(location);
        if (!editor || !editor.url || !match) {
            return `<span class="mono">${text}</span>`;
        }
        let file = match[1];
        const root = editor.base_path || '';
        if (root && !file.startsWith('/') && !/^[A-Za-z]:[\\/]/.test(file)) {
            file = root.replace(/[\\/]+$/, '') + '/' + file.replace(/^\.\//, '');
        }
        const href = editor.url.replace('{file}', encodeURI(file)).replace('{line}', match[2]);
        return `<a class="mono" href="${esc(href)}" title="Open in your editor">${text}</a>`;
    }

    function copyButton(text, label = 'Copy') {
        return `<button class="db-btn small" data-copy="${esc(text)}" title="${esc(label)}">${icon('copy')}${esc(label === 'Copy' ? '' : label)}</button>`;
    }

    // Derived data

    function levelTone(level) {
        const name = String(level || '').toLowerCase();
        if (['error', 'critical', 'alert', 'emergency'].includes(name)) {
            return 'red';
        }
        if (['warning', 'warn'].includes(name)) {
            return 'amber';
        }
        if (['info', 'notice'].includes(name)) {
            return 'blue';
        }
        if (name === 'dump') {
            return 'violet';
        }
        return '';
    }

    function queryStats(snapshot) {
        const queries = snapshot.queries || [];
        const counts = new Map();
        for (const query of queries) {
            counts.set(query.sql, (counts.get(query.sql) || 0) + 1);
        }
        const threshold = (snapshot.thresholds && snapshot.thresholds.n_plus_one) || 5;
        let duplicates = 0;
        let slow = 0;
        let time = 0;
        const nPlusOne = new Set();
        for (const query of queries) {
            const count = counts.get(query.sql);
            if (count > 1) {
                duplicates++;
            }
            if (query.slow) {
                slow++;
            }
            if (threshold > 1 && count >= threshold && /^\s*select\b/i.test(query.sql)) {
                nPlusOne.add(query.sql);
            }
            time += Number(query.duration_ms) || 0;
        }
        return { total: queries.length, counts, duplicates, slow, time, nPlusOne };
    }

    // Tabs

    const TABS = [
        {
            id: 'messages',
            label: 'Messages',
            has: (s) => Array.isArray(s.messages),
            count: (s) => s.messages.length,
            tone: (s) => (s.messages.some((m) => levelTone(m.level) === 'red') ? 'red' : ''),
            render: renderMessages,
        },
        {
            id: 'timeline',
            label: 'Timeline',
            has: () => true,
            render: renderTimeline,
        },
        {
            id: 'exceptions',
            label: 'Exceptions',
            has: (s) => Array.isArray(s.exceptions),
            count: (s) => s.exceptions.length,
            tone: (s) => (s.exceptions.length ? 'red' : ''),
            render: renderExceptions,
        },
        {
            id: 'queries',
            label: 'Queries',
            has: (s) => Array.isArray(s.queries),
            count: (s) => s.queries.length,
            tone: (s) => {
                const stats = queryStats(s);
                return stats.slow || stats.nPlusOne.size || stats.duplicates ? 'amber' : '';
            },
            render: renderQueries,
        },
        { id: 'request', label: 'Request', has: () => true, render: renderRequest },
        {
            id: 'inertia',
            label: 'Inertia',
            has: (s) => s.inertia != null,
            render: renderInertia,
        },
        { id: 'session', label: 'Session', has: (s) => s.session != null, render: renderSession },
        { id: 'auth', label: 'Auth', has: (s) => 'auth' in s, render: renderAuth },
        {
            id: 'views',
            label: 'Views',
            has: (s) => Array.isArray(s.views) && s.views.length > 0,
            count: (s) => s.views.length,
            render: renderViews,
        },
        {
            id: 'mail',
            label: 'Mail',
            has: (s) => Array.isArray(s.mail) && s.mail.length > 0,
            count: (s) => s.mail.length,
            render: renderMail,
        },
        {
            id: 'events',
            label: 'Events',
            has: (s) => Array.isArray(s.events) && s.events.length > 0,
            count: (s) => s.events.length,
            render: renderEvents,
        },
        {
            id: 'jobs',
            label: 'Jobs',
            has: (s) => Array.isArray(s.jobs) && s.jobs.length > 0,
            count: (s) => s.jobs.length,
            render: renderJobs,
        },
        {
            id: 'cache',
            label: 'Cache',
            has: (s) => Array.isArray(s.cache) && s.cache.length > 0,
            count: (s) => s.cache.length,
            render: renderCache,
        },
        {
            id: 'http',
            label: 'HTTP client',
            has: (s) => Array.isArray(s.http) && s.http.length > 0,
            count: (s) => s.http.length,
            tone: (s) => (s.http.some((r) => r.error || Number(r.status) >= 500) ? 'red' : ''),
            render: renderHttp,
        },
        { id: 'environment', label: 'Config', has: (s) => s.environment != null, render: renderEnvironment },
    ];

    function visibleTabs(snapshot) {
        return TABS.filter((tab) => !snapshot || tab.has(snapshot));
    }

    // Panels

    function renderMessages(s) {
        const levels = [...new Set(s.messages.map((m) => String(m.level || 'debug').toLowerCase()))];
        const chips = levels.length > 1
            ? `<div class="db-chips">${levels
                  .map((level) => `<button class="db-chip" data-level="${esc(level)}" aria-pressed="${state.levels.has(level)}">${esc(level)}</button>`)
                  .join('')}</div>`
            : '';
        const rows = s.messages
            .filter((m) => state.levels.size === 0 || state.levels.has(String(m.level || 'debug').toLowerCase()))
            .filter((m) => matches(m.message, m.context, m.label))
            .map((m) => {
                const context = isEmpty(m.context) ? '' : `<div style="margin-top:4px">${tree(m.context)}</div>`;
                const value = m.value !== undefined ? `<div style="margin-top:4px">${tree(m.value)}</div>` : '';
                const label = m.label ? `<span class="mono">${esc(m.label)}</span>` : '';
                return `<li class="db-row">
                    ${badge(m.level || 'debug', 'db-level ' + levelTone(m.level))}
                    <div class="db-main"><div class="db-line">${esc(m.message)}</div>${value}${context}${label || m.location ? `<div class="db-meta">${label}${m.location ? editorLink(s, m.location) : ''}</div>` : ''}</div>
                    <div class="db-side">${ms(m.at_ms)}</div>
                </li>`;
            })
            .join('');
        return {
            tools: chips,
            body: rows ? `<ul class="db-list">${rows}</ul>` : empty('No messages', 'Log lines and <span class="mono">debugbar</span> dumps from this request show up here.'),
        };
    }

    function timelineItems(s) {
        const items = [];
        for (const measure of s.measures || []) {
            items.push({ kind: 'measure', label: measure.label, at: measure.start_ms, duration: measure.duration_ms, tag: 'measure' });
        }
        for (const query of s.queries || []) {
            items.push({ kind: 'query', label: query.sql, at: query.at_ms, duration: query.duration_ms, tag: 'query' });
        }
        for (const request of s.http || []) {
            items.push({ kind: 'http', label: `${request.method} ${request.url}`, at: request.at_ms, duration: request.duration_ms, tag: 'http' });
        }
        for (const view of s.views || []) {
            items.push({ kind: 'view', label: view.name, at: view.at_ms, duration: view.duration_ms, tag: 'view' });
        }
        for (const job of s.jobs || []) {
            items.push({ kind: 'job', label: job.name, at: job.at_ms, duration: job.duration_ms, tag: 'job' });
        }
        for (const mail of s.mail || []) {
            items.push({ kind: 'mail', label: mail.subject || mail.mailable || 'Email', at: mail.at_ms, duration: 0, tag: 'mail' });
        }
        for (const event of s.events || []) {
            items.push({ kind: 'event', label: event.name, at: event.at_ms, duration: 0, tag: 'event' });
        }
        return items.sort((a, b) => (a.at || 0) - (b.at || 0));
    }

    function renderTimeline(s) {
        const total = Math.max(Number(s.duration_ms) || 0, 0.001);
        const items = timelineItems(s).filter((item) => matches(item.label, item.tag));
        const row = (item) => {
            const left = clamp(((item.at || 0) / total) * 100, 0, 100);
            const width = clamp(((item.duration || 0) / total) * 100, 0, 100 - left);
            const mark = item.duration
                ? `<div class="db-tl-bar ${item.kind}" style="left:${left}%;width:${width}%"></div>`
                : `<div class="db-tl-dot" style="left:${left}%"></div>`;
            return `<div class="db-tl-row" title="${esc(item.label)}">
                <div class="db-tl-label">${badge(item.tag)}<span class="${item.kind === 'query' ? 'mono' : ''}">${esc(item.label)}</span></div>
                <div class="db-tl-track">${mark}</div>
                <div class="db-tl-time">${item.duration ? ms(item.duration) : '@' + ms(item.at)}</div>
            </div>`;
        };
        const ticks = [0, 0.25, 0.5, 0.75, 1].map((f) => `<span>${ms(total * f)}</span>`).join('');
        const shown = items.slice(0, 400);
        return {
            tools: `<span class="db-muted">${plural(items.length, 'span')} in ${ms(total)}</span>`,
            body: `<div class="db-timeline">
                <div class="db-tl-axis"><span></span><div>${ticks}</div><span></span></div>
                ${row({ kind: 'request', label: `${s.method} ${s.uri}`, at: 0, duration: total, tag: 'request' })}
                ${shown.map(row).join('')}
                ${items.length > shown.length ? `<div class="db-empty">${items.length - shown.length} more not shown</div>` : ''}
                ${items.length === 0 ? empty('Nothing else happened', 'Queries, outgoing requests, views, and <span class="mono">debugbar</span> measures show up here.') : ''}
            </div>`,
        };
    }

    function renderExceptions(s) {
        const rows = s.exceptions
            .filter((e) => matches(e.class, e.message, e.location))
            .map((e) => {
                const stack = Array.isArray(e.stack) ? e.stack.join('\n') : e.stack;
                const chain = Array.isArray(e.chain) && e.chain.length > 1
                    ? `<div class="db-meta" style="display:block">Caused by:<ol style="margin:4px 0 0 18px;padding:0">${e.chain.slice(1).map((c) => `<li>${esc(c)}</li>`).join('')}</ol></div>`
                    : '';
                return `<li class="db-row" style="display:block">
                    <div class="db-flex">${badge(e.class || 'Error', 'red')}${e.status ? badge(e.status) : ''}<span class="db-spacer"></span><span class="db-muted">${ms(e.at_ms)}</span></div>
                    <div style="margin-top:6px;font-weight:500" class="db-line">${esc(e.message)}</div>
                    <div class="db-meta">${editorLink(s, e.location)}</div>
                    ${chain}
                    ${stack ? `<details style="margin-top:6px"><summary class="db-muted" style="cursor:pointer">Stack trace</summary><pre class="db-pre" style="margin-top:6px">${esc(stack)}</pre></details>` : ''}
                </li>`;
            })
            .join('');
        return { tools: '', body: rows ? `<ul class="db-list">${rows}</ul>` : empty('No exceptions', 'Errors this request reported show up here.') };
    }

    function renderQueries(s) {
        const stats = queryStats(s);
        const slowMs = (s.thresholds && s.thresholds.slow_query_ms) || 100;
        const filters = [
            ['all', `All ${stats.total}`],
            ['duplicates', `Duplicates ${stats.duplicates}`],
            ['slow', `Slow ${stats.slow}`],
        ]
            .map(([id, label]) => `<button class="db-chip" data-query-filter="${id}" aria-pressed="${state.queryFilter === id}">${label}</button>`)
            .join('');
        const cards = `<div class="db-cards">
            <div class="db-card"><div class="label">Queries</div><div class="value">${stats.total}</div></div>
            <div class="db-card"><div class="label">Total time</div><div class="value">${ms(stats.time)}</div></div>
            <div class="db-card ${stats.duplicates ? 'warn' : ''}"><div class="label">Duplicates</div><div class="value">${stats.duplicates}</div></div>
            <div class="db-card ${stats.slow ? 'bad' : ''}"><div class="label">Slow (≥ ${slowMs}ms)</div><div class="value">${stats.slow}</div></div>
            ${s.queries_dropped ? `<div class="db-card warn"><div class="label">Not recorded</div><div class="value">${s.queries_dropped}</div></div>` : ''}
        </div>`;
        const hints = [...stats.nPlusOne]
            .map((text) => `<div class="db-callout amber">${icon('alert')}<div><strong>Possible N+1 query</strong>: this select ran ${stats.counts.get(text)} times. Load the relation up front instead.<pre class="db-sql mono" style="margin-top:4px">${sql(text)}</pre></div></div>`)
            .join('');
        const rows = s.queries
            .map((query, index) => ({ query, index }))
            .filter(({ query }) => {
                if (state.queryFilter === 'duplicates' && stats.counts.get(query.sql) < 2) {
                    return false;
                }
                if (state.queryFilter === 'slow' && !query.slow) {
                    return false;
                }
                return matches(query.sql, query.bindings, query.location, query.connection);
            })
            .map(({ query, index }) => {
                const count = stats.counts.get(query.sql);
                const bindings = Array.isArray(query.bindings) && query.bindings.length
                    ? `<span>Bindings: <span class="mono">${query.bindings
                          .map((b) => (b && typeof b === 'object' ? (b.value == null ? esc(b.type || '?') : `${esc(JSON.stringify(b.value))}<span class="db-muted">:${esc(b.type || '')}</span>`) : esc(JSON.stringify(b))))
                          .join(', ')}</span></span>`
                    : '';
                const meta = [
                    query.connection ? `<span>${esc(query.connection)}</span>` : '',
                    bindings,
                    query.location ? editorLink(s, query.location) : '',
                    query.rows != null ? `<span>${plural(query.rows, 'row')}</span>` : '',
                ].filter(Boolean).join('');
                return `<li class="db-row">
                    <span class="db-muted mono" style="width:26px;text-align:right">${index + 1}</span>
                    <div class="db-main"><pre class="db-sql mono">${sql(query.sql)}</pre>${meta ? `<div class="db-meta">${meta}</div>` : ''}</div>
                    <div class="db-side">
                        ${count > 1 ? badge('×' + count, 'amber') : ''}
                        ${query.slow ? badge('slow', 'red') : ''}
                        <span style="min-width:58px;text-align:right">${ms(query.duration_ms)}</span>
                        ${copyButton(query.sql)}
                    </div>
                </li>`;
            })
            .join('');
        return {
            tools: `<div class="db-chips">${filters}</div>`,
            body: stats.total
                ? `${cards}${hints}${rows ? `<ul class="db-list">${rows}</ul>` : empty('No queries match')}`
                : empty('No queries', 'This request didn’t touch the database.'),
        };
    }

    function curl(s) {
        const request = s.request || {};
        const parts = [`curl -X ${s.method} '${(s.url || s.uri).replace(/'/g, "'\\''")}'`];
        for (const [name, value] of Object.entries(request.headers || {})) {
            if (/^(host|content-length|connection)$/i.test(name) || value === '********') {
                continue;
            }
            parts.push(`-H '${name}: ${String(value).replace(/'/g, "'\\''")}'`);
        }
        if (request.payload != null && typeof request.payload === 'object') {
            parts.push(`--data '${JSON.stringify(request.payload).replace(/'/g, "'\\''")}'`);
        }
        return parts.join(' \\\n  ');
    }

    function renderRequest(s) {
        const request = s.request || {};
        const response = s.response || {};
        const summary = {
            Method: s.method,
            URL: s.url || s.uri,
            Status: s.status,
            Duration: ms(s.duration_ms),
            'IP address': request.ip,
            'Request ID': request.id,
            'AJAX': !!s.ajax,
            'Inertia visit': !!s.inertia_request,
            Time: s.at ? new Date(s.at).toLocaleString() : null,
        };
        const left = section('Request', kv(summary))
            + (isEmpty(request.query) ? '' : section('Query string', kv(request.query, { monoValues: true })))
            + (request.payload == null ? '' : section('Payload', `<div style="padding:4px 14px 10px">${typeof request.payload === 'object' ? tree(request.payload) : `<span class="db-muted">${esc(request.payload)}</span>`}</div>`))
            + section('Headers', kv(request.headers, { mono: true, monoValues: true, empty: 'No headers' }))
            + (Array.isArray(request.cookies) && request.cookies.length ? section('Cookies', `<div style="padding:4px 14px 10px" class="db-chips">${request.cookies.map((c) => badge(c)).join('')}</div>`) : '');
        const right = section('Response', kv({
            Status: response.status ?? s.status,
            'Content type': response.content_type,
            Size: response.size != null ? bytes(response.size) : null,
            Redirect: response.location,
        }))
            + section('Headers', kv(response.headers, { mono: true, monoValues: true, empty: 'No headers' }));
        const route = s.route ? renderRoute(s).body : '';
        return {
            tools: `<button class="db-btn" data-copy="${esc(curl(s))}">${icon('copy')}Copy as cURL</button>`,
            body: `<div class="db-grid"><div>${left}</div><div>${right}${route ? section('Route', route) : ''}</div></div>`,
        };
    }

    function renderRoute(s) {
        const route = s.route || {};
        const middleware = Array.isArray(route.middleware) && route.middleware.length
            ? `<ol class="mono" style="margin:0;padding-left:18px">${route.middleware.map((m) => `<li>${esc(m)}</li>`).join('')}</ol>`
            : null;
        const rows = {
            URI: route.uri,
            Name: route.name,
            Handler: route.handler,
            Methods: Array.isArray(route.methods) ? route.methods.join(', ') : route.methods,
            Domain: route.domain,
            Location: route.location,
        };
        let body = kv(rows);
        if (middleware) {
            body += section('Middleware', `<div style="padding:4px 14px 12px">${middleware}</div>`);
        }
        if (!isEmpty(route.params)) {
            body += section('Parameters', kv(route.params, { monoValues: true }));
        }
        return { tools: '', body };
    }

    function renderInertia(s) {
        const page = s.inertia || {};
        const props = page.props || {};
        const total = size(props);
        const rows = Object.entries(props)
            .filter(([key, value]) => matches(key, value))
            .map(([key, value]) => {
                const weight = size(value);
                const share = total ? Math.round((weight / total) * 100) : 0;
                return `<tr><td class="mono">${esc(key)}</td><td class="num">${bytes(weight)}${share >= 40 && weight > 2048 ? ' ' + badge(share + '%', 'amber') : ''}</td><td>${tree(value)}</td></tr>`;
            })
            .join('');
        const meta = kv({
            Component: page.component,
            URL: page.url,
            Version: page.version,
            'Props size': bytes(total),
            'Encrypted history': page.encryptHistory,
            'Deferred props': page.deferredProps,
            'Merge props': page.mergeProps,
        });
        return {
            tools: `<span class="db-muted">${s.inertia_partial ? 'Partial reload' : s.inertia_request ? 'Inertia visit' : 'First load'}</span>`,
            body: meta + section('Props', rows ? `<table class="db-table"><thead><tr><th>Prop</th><th class="num">Size</th><th>Value</th></tr></thead><tbody>${rows}</tbody></table>` : empty('No props')),
        };
    }

    function renderSession(s) {
        const data = s.session || {};
        if (isEmpty(data)) {
            return { tools: '', body: empty('The session is empty') };
        }
        return { tools: '', body: kv(data, { mono: true }) };
    }

    function renderAuth(s) {
        if (s.auth == null) {
            return {
                tools: '',
                body: empty('No user recorded', s.auth_hint ? esc(s.auth_hint) : 'A guest, or the request ran without the debugbar’s RecordUser middleware.'),
            };
        }
        const auth = s.auth;
        return {
            tools: auth.guard ? badge(auth.guard) : '',
            body: kv({ 'User ID': auth.id, Type: auth.type }) + (auth.user ? section('User', `<div style="padding:4px 14px 12px">${tree(auth.user)}</div>`) : ''),
        };
    }

    function renderViews(s) {
        const rows = s.views
            .filter((v) => matches(v.name))
            .map((v) => `<tr><td class="mono">${esc(v.name)}</td><td class="num">${ms(v.at_ms)}</td><td class="num">${v.duration_ms != null ? ms(v.duration_ms) : ''}</td></tr>`)
            .join('');
        return {
            tools: '',
            body: rows ? `<table class="db-table"><thead><tr><th>View</th><th class="num">At</th><th class="num">Render time</th></tr></thead><tbody>${rows}</tbody></table>` : empty('No views rendered'),
        };
    }

    function renderMail(s) {
        const mails = s.mail.filter((m) => matches(m.subject, m.to, m.from, m.mailable, m.mailer));
        if (!mails.length) {
            return { tools: '', body: empty('No mail sent', 'Emails this request sent show up here, with a preview when MAIL_MAILER is log.') };
        }
        const index = clamp(state.mailIndex, 0, mails.length - 1);
        const mail = mails[index];
        const list = mails
            .map((m, i) => `<div class="db-row" data-mail="${i}" aria-selected="${i === index}"><div class="db-main"><div class="db-line" style="font-weight:500">${esc(m.subject || m.mailable || 'Email')}</div><div class="db-meta"><span>${esc(m.to || '')}</span></div></div><div class="db-side">${ms(m.at_ms)}</div></div>`)
            .join('');
        const hasHtml = !!mail.html;
        const view = state.mailView === 'text' || !hasHtml ? 'text' : 'html';
        const fields = { Subject: mail.subject, From: mail.from, To: mail.to, Cc: mail.cc, Bcc: mail.bcc, Mailer: mail.mailer, Mailable: mail.mailable };
        const headers = kv(Object.fromEntries(Object.entries(fields).filter(([, value]) => value != null && value !== '')));
        let preview;
        if (view === 'html' && hasHtml) {
            preview = `<iframe sandbox="" title="Email preview" srcdoc="${esc(mail.html)}"></iframe>`;
        } else if (mail.text) {
            preview = `<pre class="db-pre" style="margin:12px 14px;max-height:none">${esc(mail.text)}</pre>`;
        } else {
            preview = empty('No preview', `Sent with the ${esc(mail.mailer || '')} mailer. Previews show up when <span class="mono">MAIL_MAILER=log</span>.`);
        }
        const switcher = hasHtml && mail.text
            ? `<div class="db-chips" style="padding:8px 14px"><button class="db-chip" data-mail-view="html" aria-pressed="${view === 'html'}">HTML</button><button class="db-chip" data-mail-view="text" aria-pressed="${view === 'text'}">Text</button></div>`
            : '';
        return {
            tools: '',
            body: `<div class="db-mail"><div class="db-mail-list">${list}</div><div class="db-mail-view">${headers}${switcher}${preview}</div></div>`,
        };
    }

    function renderEvents(s) {
        const rows = s.events
            .filter((e) => matches(e.name, e.payload))
            .map((e) => `<li class="db-row"><div class="db-main"><div class="db-line mono" style="font-weight:500">${esc(e.name)}</div>${isEmpty(e.payload) ? '' : `<div style="margin-top:4px">${tree(e.payload)}</div>`}</div><div class="db-side">${ms(e.at_ms)}</div></li>`)
            .join('');
        return { tools: '', body: rows ? `<ul class="db-list">${rows}</ul>` : empty('No events dispatched') };
    }

    function renderJobs(s) {
        const rows = s.jobs
            .filter((j) => matches(j.name, j.queue, j.outcome))
            .map((j) => `<tr><td class="mono">${esc(j.name)}</td><td>${esc(j.connection || '')}${j.queue ? ' / ' + esc(j.queue) : ''}</td><td>${j.outcome ? badge(j.outcome, /fail/i.test(j.outcome) ? 'red' : 'green') : ''}</td><td class="num">${j.duration_ms != null ? ms(j.duration_ms) : ''}</td></tr>`)
            .join('');
        return {
            tools: '',
            body: rows ? `<table class="db-table"><thead><tr><th>Job</th><th>Queue</th><th>Outcome</th><th class="num">Duration</th></tr></thead><tbody>${rows}</tbody></table>` : empty('No jobs ran', 'Jobs that run during the request, such as on the sync connection, show up here.'),
        };
    }

    function renderCache(s) {
        const tally = { hit: 0, missed: 0, written: 0, forgotten: 0 };
        for (const entry of s.cache) {
            const op = String(entry.op || '').toLowerCase();
            if (op in tally) {
                tally[op]++;
            }
        }
        const reads = tally.hit + tally.missed;
        const ratio = reads ? Math.round((tally.hit / reads) * 100) + '%' : '—';
        const tone = { hit: 'green', missed: 'amber', written: 'blue', forgotten: '', flushed: 'red' };
        const rows = s.cache
            .filter((c) => matches(c.key, c.op, c.store))
            .map((c) => `<tr><td>${badge(c.op, tone[String(c.op).toLowerCase()] || '')}</td><td class="mono">${esc(c.key ?? '')}</td><td>${esc(c.store ?? '')}</td><td class="num">${ms(c.at_ms)}</td></tr>`)
            .join('');
        return {
            tools: '',
            body: s.cache.length
                ? `<div class="db-cards"><div class="db-card"><div class="label">Hits</div><div class="value">${tally.hit}</div></div><div class="db-card ${tally.missed ? 'warn' : ''}"><div class="label">Misses</div><div class="value">${tally.missed}</div></div><div class="db-card"><div class="label">Writes</div><div class="value">${tally.written}</div></div><div class="db-card"><div class="label">Hit ratio</div><div class="value">${ratio}</div></div></div><table class="db-table"><thead><tr><th>Operation</th><th>Key</th><th>Store</th><th class="num">At</th></tr></thead><tbody>${rows}</tbody></table>`
                : empty('No cache operations'),
        };
    }

    function renderHttp(s) {
        const rows = s.http
            .filter((r) => matches(r.url, r.method, r.status, r.error))
            .map((r) => `<tr><td><span class="db-method">${esc(r.method)}</span></td><td class="mono" style="overflow-wrap:anywhere">${esc(r.url)}${r.error ? `<div class="db-meta" style="color:var(--red)">${esc(r.error)}</div>` : ''}</td><td class="${statusClass(r.status)}">${esc(r.status ?? (r.error ? 'failed' : ''))}</td><td class="num">${ms(r.duration_ms)}</td></tr>`)
            .join('');
        return {
            tools: '',
            body: rows ? `<table class="db-table"><thead><tr><th>Method</th><th>URL</th><th>Status</th><th class="num">Duration</th></tr></thead><tbody>${rows}</tbody></table>` : empty('No outgoing requests', 'Requests made with the framework’s HTTP client show up here.'),
        };
    }

    function renderEnvironment(s) {
        const env = s.environment || {};
        let body = section('Application', kv(env.app));
        body += section('Runtime', kv(env.runtime));
        if (Array.isArray(env.packages) && env.packages.length) {
            body += section('Packages', `<div style="padding:4px 14px 12px" class="db-chips">${env.packages.map((p) => badge(p)).join('')}</div>`);
        }
        if (!isEmpty(env.debugbar)) {
            body += section('Debugbar', kv(env.debugbar));
        }
        return { tools: '', body };
    }

    // The shadow root

    const host = document.createElement('laravel-debugbar');
    host.style.all = 'initial';
    const root = host.attachShadow({ mode: 'open' });
    root.innerHTML = `<link rel="stylesheet" href="${esc(CSS)}"><div class="db" part="debugbar" style="display:none"></div>`;
    const shell = root.querySelector('.db');
    root.querySelector('link').addEventListener('load', () => {
        shell.style.display = '';
    });
    // Show the toolbar even if the stylesheet fails, rather than never.
    setTimeout(() => {
        shell.style.display = '';
    }, 1500);

    function currentSnapshot() {
        return state.snapshots.get(state.current) || null;
    }

    function render() {
        updateTheme();
        const snapshot = currentSnapshot();
        if (state.minimized) {
            shell.innerHTML = renderFab(snapshot);
            return;
        }
        const tabs = visibleTabs(snapshot);
        if (!tabs.some((tab) => tab.id === state.tab)) {
            state.tab = tabs[0] ? tabs[0].id : 'messages';
        }
        shell.innerHTML = `${state.open ? renderPanelShell(snapshot) : ''}${state.menu ? renderMenu() : ''}${renderBar(snapshot, tabs)}${state.toast ? `<div class="db-toast">${esc(state.toast)}</div>` : ''}`;
        if (state.open) {
            renderPanelBody();
        }
    }

    function renderFab(snapshot) {
        const errors = snapshot && ((snapshot.exceptions || []).length || (snapshot.messages || []).some((m) => levelTone(m.level) === 'red'));
        return `<button class="db-fab" data-action="restore" title="Show the debugbar (Alt+Shift+D)"><span class="db-logo">${icon('bug')}</span>${snapshot ? ms(snapshot.duration_ms) : 'Debugbar'}${errors ? '<span class="dot"></span>' : ''}</button>`;
    }

    function renderBar(snapshot, tabs) {
        const tabButtons = tabs
            .map((tab) => {
                let count = '';
                if (snapshot && tab.count) {
                    const n = tab.count(snapshot);
                    const tone = tab.tone ? tab.tone(snapshot) : '';
                    count = n || tone ? `<span class="db-count ${tone}">${n}</span>` : '';
                }
                return `<button class="db-tab" data-tab="${tab.id}" aria-selected="${state.open && state.tab === tab.id}">${esc(tab.label)}${count}</button>`;
            })
            .join('');
        let metrics = '';
        if (snapshot) {
            const thresholds = snapshot.thresholds || {};
            const stats = queryStats(snapshot);
            const slow = thresholds.slow_request_ms || 1000;
            const memory = snapshot.memory && (snapshot.memory.peak || snapshot.memory.allocated);
            metrics = `<div class="db-metrics">
                <span class="db-metric ${snapshot.duration_ms >= slow ? 'bad' : snapshot.duration_ms >= slow / 2 ? 'warn' : ''}" title="Request duration">${icon('clock')}${ms(snapshot.duration_ms)}</span>
                ${Array.isArray(snapshot.queries) ? `<span class="db-metric ${stats.nPlusOne.size || stats.slow ? 'warn' : ''}" title="Queries and their total time">${icon('database')}${stats.total} · ${ms(stats.time)}</span>` : ''}
                ${memory ? `<span class="db-metric memory" title="${esc(snapshot.memory.label || 'Memory')}">${icon('memory')}${bytes(memory)}</span>` : ''}
            </div>`;
        }
        const picker = snapshot
            ? `<span class="db-method ${statusClass(snapshot.status)}" style="width:auto">${esc(snapshot.method)}</span><span class="db-uri mono">${esc(snapshot.uri)}</span><span class="${statusClass(snapshot.status)}">${esc(snapshot.status)}</span>`
            : `<span class="db-muted">${state.missing.has(state.current) ? 'Request expired' : 'Loading…'}</span>`;
        const unseen = state.unseen ? `<span class="db-count amber">${state.unseen}</span>` : '';
        return `<div class="db-bar">
            <button class="db-brand" data-action="toggle" title="Toggle the panel (Alt+Shift+D)"><span class="db-logo">${icon('bug')}</span><span>Debugbar</span></button>
            <div class="db-tabs" role="tablist">${tabButtons}</div>
            <div class="db-spacer"></div>
            ${metrics}
            <button class="db-picker" data-action="menu" title="Recent requests">${picker}${unseen}${icon(state.menu ? 'chevronUp' : 'chevronDown')}</button>
            <button class="db-icon-button" data-action="toggle" title="${state.open ? 'Close the panel' : 'Open the panel'}">${icon(state.open ? 'chevronDown' : 'chevronUp')}</button>
            <button class="db-icon-button" data-action="minimize" title="Minimize">${icon('minus')}</button>
        </div>`;
    }

    function renderPanelShell(snapshot) {
        const tab = TABS.find((t) => t.id === state.tab);
        const loading = !snapshot;
        return `<div class="db-panel" style="height:${state.height}px">
            <div class="db-resize" data-action="resize" title="Drag to resize"></div>
            <div class="db-panel-head">
                <span class="db-panel-title">${esc(tab ? tab.label : '')}</span>
                <span class="db-panel-sub" data-slot="sub"></span>
                <span class="db-spacer"></span>
                <span data-slot="tools"></span>
                ${loading ? '' : `<label class="db-search">${icon('search')}<input type="search" placeholder="Filter" value="${esc(state.search)}" data-action="search"></label>`}
            </div>
            <div class="db-panel-body" data-slot="body"></div>
        </div>`;
    }

    function renderPanelBody() {
        const body = shell.querySelector('[data-slot="body"]');
        const tools = shell.querySelector('[data-slot="tools"]');
        const sub = shell.querySelector('[data-slot="sub"]');
        if (!body) {
            return;
        }
        const snapshot = currentSnapshot();
        if (!snapshot) {
            body.innerHTML = state.missing.has(state.current)
                ? empty('This request is no longer stored', 'The debugbar keeps the most recent requests in memory, and the server may have restarted.')
                : empty('Loading…');
            return;
        }
        const tab = TABS.find((t) => t.id === state.tab);
        let result;
        try {
            result = tab.render(snapshot);
        } catch (error) {
            result = { tools: '', body: empty('This tab couldn’t be shown', esc(error && error.message)) };
        }
        const scroll = body.scrollTop;
        body.innerHTML = result.body;
        body.scrollTop = scroll;
        tools.innerHTML = result.tools || '';
        sub.textContent = `${snapshot.method} ${snapshot.uri}`;
    }

    function renderMenu() {
        const rows = state.history
            .map((item) => {
                const flags = [item.inertia ? badge('inertia', 'violet') : item.ajax ? badge('ajax', 'blue') : '', item.exceptions ? badge(plural(item.exceptions, 'error'), 'red') : '']
                    .filter(Boolean)
                    .join('');
                return `<div class="db-row" data-request="${esc(item.id)}" aria-selected="${item.id === state.current}">
                    <span class="db-method ${statusClass(item.status)}">${esc(item.method || '')}</span>
                    <div class="db-main mono" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(item.uri || item.id)}</div>
                    <div class="db-side">${flags}<span class="${statusClass(item.status)}">${esc(item.status ?? '')}</span><span style="min-width:52px;text-align:right">${item.duration_ms != null ? ms(item.duration_ms) : ''}</span><span style="min-width:56px;text-align:right">${esc(ago(item.at))}</span></div>
                </div>`;
            })
            .join('');
        return `<div class="db-menu">
            <div class="db-menu-head"><strong>Recent requests</strong><span class="db-flex"><button class="db-chip" data-action="follow" aria-pressed="${state.follow}" title="Switch to each new AJAX request as it finishes">Follow AJAX</button><button class="db-btn small" data-action="refresh">${icon('refresh')}Refresh</button></span></div>
            ${rows || empty('No requests yet')}
        </div>`;
    }

    // Theme

    const html = document.documentElement;

    function updateTheme() {
        let dark;
        if (html.classList.contains('dark')) {
            dark = true;
        } else if (html.classList.contains('light') || html.dataset.theme === 'light') {
            dark = false;
        } else if (html.dataset.theme === 'dark') {
            dark = true;
        } else {
            dark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches && !/light/.test(getComputedStyle(html).colorScheme || '');
        }
        if (dark !== state.dark) {
            state.dark = dark;
        }
        shell.classList.toggle('dark', dark);
    }

    new MutationObserver(updateTheme).observe(html, { attributes: true, attributeFilter: ['class', 'data-theme', 'style'] });
    if (window.matchMedia) {
        window.matchMedia('(prefers-color-scheme: dark)').addEventListener?.('change', updateTheme);
    }

    // Data

    async function getJSON(path) {
        const response = await nativeFetch(BASE + path, { headers: { Accept: 'application/json' }, credentials: 'same-origin' });
        if (response.status === 404) {
            return null;
        }
        if (!response.ok) {
            throw new Error(`The debugbar answered ${response.status}`);
        }
        return response.json();
    }

    async function load(id) {
        if (!id || state.snapshots.has(id)) {
            return state.snapshots.get(id);
        }
        try {
            const snapshot = await getJSON('/requests/' + encodeURIComponent(id));
            if (!snapshot) {
                state.missing.add(id);
                return null;
            }
            state.snapshots.set(id, snapshot);
            remember(summaryOf(snapshot));
            // Keep memory in check on long sessions.
            if (state.snapshots.size > 60) {
                const oldest = state.snapshots.keys().next().value;
                if (oldest !== state.current) {
                    state.snapshots.delete(oldest);
                }
            }
            return snapshot;
        } catch (error) {
            console.warn('[debugbar]', error);
            return null;
        }
    }

    function summaryOf(snapshot) {
        return {
            id: snapshot.id,
            at: snapshot.at,
            method: snapshot.method,
            uri: snapshot.uri,
            status: snapshot.status,
            duration_ms: snapshot.duration_ms,
            ajax: snapshot.ajax,
            inertia: !!snapshot.inertia_request,
            exceptions: (snapshot.exceptions || []).length,
        };
    }

    function remember(summary) {
        const index = state.history.findIndex((item) => item.id === summary.id);
        if (index >= 0) {
            state.history[index] = { ...state.history[index], ...summary };
        } else {
            state.history.unshift(summary);
        }
        state.history.sort((a, b) => String(b.id).localeCompare(String(a.id)));
        state.history = state.history.slice(0, 100);
    }

    async function refreshHistory() {
        try {
            const list = await getJSON('/requests');
            for (const summary of (list && list.requests) || []) {
                remember(summary);
            }
        } catch (error) {
            console.warn('[debugbar]', error);
        }
        render();
    }

    async function select(id) {
        state.current = id;
        state.unseen = 0;
        state.mailIndex = 0;
        render();
        await load(id);
        render();
    }

    function captured(id, info) {
        if (!id || id === state.current) {
            return;
        }
        remember({ id, method: info.method, uri: info.uri, status: info.status, ajax: true, inertia: info.inertia, at: new Date().toISOString() });
        if (state.follow || info.inertia) {
            select(id);
        } else {
            state.unseen++;
            render();
        }
    }

    // Following fetch and XMLHttpRequest

    const nativeFetch = window.fetch ? window.fetch.bind(window) : null;

    function sameOrigin(url) {
        try {
            const parsed = new URL(url, location.href);
            return parsed.origin === location.origin && !parsed.pathname.startsWith(BASE + '/');
        } catch {
            return false;
        }
    }

    function pathOf(url) {
        try {
            const parsed = new URL(url, location.href);
            return parsed.pathname + parsed.search;
        } catch {
            return String(url);
        }
    }

    function hasInertiaHeader(headers) {
        if (!headers) {
            return false;
        }
        if (typeof headers.get === 'function') {
            return headers.get('X-Inertia') != null;
        }
        if (Array.isArray(headers)) {
            return headers.some(([name]) => String(name).toLowerCase() === 'x-inertia');
        }
        return Object.keys(headers).some((name) => name.toLowerCase() === 'x-inertia');
    }

    if (nativeFetch) {
        window.fetch = function (input, init) {
            const promise = nativeFetch(input, init);
            try {
                const url = typeof input === 'string' || input instanceof URL ? String(input) : input.url;
                if (sameOrigin(url)) {
                    const method = ((init && init.method) || (input && input.method) || 'GET').toUpperCase();
                    const inertia = hasInertiaHeader(init && init.headers) || hasInertiaHeader(input && input.headers);
                    promise.then(
                        (response) => captured(response.headers.get(HEADER), { method, uri: pathOf(url), status: response.status, inertia }),
                        () => {},
                    );
                }
            } catch {
                // Never break the page's own request.
            }
            return promise;
        };
    }

    const XHR = window.XMLHttpRequest && window.XMLHttpRequest.prototype;
    if (XHR) {
        const open = XHR.open;
        const setRequestHeader = XHR.setRequestHeader;
        const send = XHR.send;
        XHR.open = function (method, url, ...rest) {
            this.__debugbar = { method: String(method || 'GET').toUpperCase(), url: String(url), inertia: false };
            return open.call(this, method, url, ...rest);
        };
        XHR.setRequestHeader = function (name, value) {
            if (this.__debugbar && String(name).toLowerCase() === 'x-inertia') {
                this.__debugbar.inertia = true;
            }
            return setRequestHeader.call(this, name, value);
        };
        XHR.send = function (...args) {
            const info = this.__debugbar;
            if (info && sameOrigin(info.url)) {
                this.addEventListener('loadend', () => {
                    try {
                        captured(this.getResponseHeader(HEADER), { method: info.method, uri: pathOf(info.url), status: this.status, inertia: info.inertia });
                    } catch {
                        // A cross-origin redirect hides the headers.
                    }
                });
            }
            return send.apply(this, args);
        };
    }

    // Events

    function toast(message) {
        state.toast = message;
        render();
        clearTimeout(toast.timer);
        toast.timer = setTimeout(() => {
            state.toast = '';
            render();
        }, 1400);
    }

    async function copy(text) {
        try {
            await navigator.clipboard.writeText(text);
            toast('Copied');
        } catch {
            const area = document.createElement('textarea');
            area.value = text;
            area.style.position = 'fixed';
            area.style.opacity = '0';
            document.body.appendChild(area);
            area.select();
            document.execCommand('copy');
            area.remove();
            toast('Copied');
        }
    }

    shell.addEventListener('click', (event) => {
        const target = event.target.closest('button, [data-request], [data-mail]');
        if (!target || !shell.contains(target)) {
            return;
        }
        const data = target.dataset;
        if (data.copy != null) {
            copy(data.copy);
            return;
        }
        if (data.tab) {
            if (state.open && state.tab === data.tab) {
                state.open = false;
            } else {
                state.open = true;
                state.tab = data.tab;
                state.search = '';
            }
            state.menu = false;
            persist();
            render();
            return;
        }
        if (data.request) {
            state.menu = false;
            select(data.request);
            return;
        }
        if (data.mail != null) {
            state.mailIndex = Number(data.mail);
            renderPanelBody();
            return;
        }
        if (data.mailView) {
            state.mailView = data.mailView;
            renderPanelBody();
            return;
        }
        if (data.level) {
            if (state.levels.has(data.level)) {
                state.levels.delete(data.level);
            } else {
                state.levels.add(data.level);
            }
            renderPanelBody();
            return;
        }
        if (data.queryFilter) {
            state.queryFilter = data.queryFilter;
            renderPanelBody();
            return;
        }
        switch (data.action) {
            case 'toggle':
                state.open = !state.open;
                state.menu = false;
                persist();
                render();
                break;
            case 'minimize':
                state.minimized = true;
                state.menu = false;
                persist();
                render();
                break;
            case 'restore':
                state.minimized = false;
                persist();
                render();
                break;
            case 'menu':
                state.menu = !state.menu;
                render();
                if (state.menu) {
                    refreshHistory();
                }
                break;
            case 'follow':
                state.follow = !state.follow;
                persist();
                render();
                break;
            case 'refresh':
                refreshHistory();
                break;
        }
    });

    shell.addEventListener(
        'wheel',
        (event) => {
            const tabs = event.target.closest && event.target.closest('.db-tabs');
            if (tabs && Math.abs(event.deltaY) > Math.abs(event.deltaX) && tabs.scrollWidth > tabs.clientWidth) {
                tabs.scrollLeft += event.deltaY;
                event.preventDefault();
            }
        },
        { passive: false },
    );

    shell.addEventListener('input', (event) => {
        if (event.target.dataset && event.target.dataset.action === 'search') {
            state.search = event.target.value;
            renderPanelBody();
        }
    });

    shell.addEventListener('mousedown', (event) => {
        if (!event.target.dataset || event.target.dataset.action !== 'resize') {
            return;
        }
        event.preventDefault();
        shell.classList.add('db-resizing');
        const panel = shell.querySelector('.db-panel');
        const move = (e) => {
            state.height = clamp(window.innerHeight - e.clientY - 36, 140, window.innerHeight - 80);
            panel.style.height = state.height + 'px';
        };
        const up = () => {
            shell.classList.remove('db-resizing');
            window.removeEventListener('mousemove', move);
            window.removeEventListener('mouseup', up);
            persist();
        };
        window.addEventListener('mousemove', move);
        window.addEventListener('mouseup', up);
    });

    document.addEventListener('keydown', (event) => {
        if (event.altKey && event.shiftKey && (event.key === 'D' || event.key === 'd' || event.code === 'KeyD')) {
            event.preventDefault();
            if (state.minimized) {
                state.minimized = false;
            } else {
                state.open = !state.open;
            }
            persist();
            render();
        }
    });

    document.addEventListener('click', (event) => {
        if (state.menu && !event.composedPath().includes(host)) {
            state.menu = false;
            render();
        }
    });

    // Start

    function mount() {
        if (!document.body.contains(host)) {
            document.body.appendChild(host);
        }
        render();
        select(FIRST);
    }

    window.LaravelDebugbar = {
        show: select,
        open(tab) {
            state.minimized = false;
            state.open = true;
            if (tab) {
                state.tab = tab;
            }
            persist();
            render();
        },
        close() {
            state.open = false;
            persist();
            render();
        },
        get current() {
            return currentSnapshot();
        },
    };

    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', mount, { once: true });
    } else {
        mount();
    }
})();
