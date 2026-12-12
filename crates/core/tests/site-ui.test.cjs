const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const { setImmediate } = require('node:timers/promises');

const main = fs.readFileSync(path.join(__dirname, '../assets/main.js'), 'utf8');
const entry = {
    title: 'Getting Started', route_path: '/guide/start', content: '起步指南',
    sections: [{ heading: 'Installing', anchor: 'install', content: 'Download Novel' }]
};

// Exercise the shipped browser script with a controllable fetch and debounce clock.
function searchPage(base) {
    const element = () => ({
        value: '', children: [], dataset: {}, style: {}, handlers: {},
        classList: { add() {}, remove() {} },
        get firstChild() { return this.children[0]; },
        removeChild() { this.children.shift(); },
        appendChild(el) { this.children.push(el); },
        addEventListener(type, callback) { this.handlers[type] = callback; }
    });
    const input = element(), results = element(), requests = [];
    let timer;
    const document = {
        documentElement: { lang: 'zh-CN' },
        getElementById(id) { return { 'search-input': input, 'search-results': results }[id]; },
        querySelector(q) { return q === 'meta[name="novel-base"]' ? { content: base } : null; },
        querySelectorAll() { return []; },
        createElement: element, createDocumentFragment: element,
        createTextNode: text => ({ textContent: text }), addEventListener() {}
    };
    const storage = { getItem() { return null; } };
    vm.runInNewContext(main, {
        document, window: { matchMedia() { return { matches: false }; } },
        localStorage: storage, sessionStorage: storage, requestAnimationFrame() {},
        setTimeout(fn) { timer = fn; }, clearTimeout() { timer = undefined; },
        fetch(url) { return new Promise(resolve => requests.push({ url, resolve })); }
    });
    return {
        requests, input, results,
        type(query) {
            input.value = query;
            input.handlers.input();
            if (timer) timer();
        },
        href() { return results.firstChild.children[0].href; }
    };
}

for (const base of ['/', '/manual/']) {
    test('waits for one search index and resolves results under ' + base, async () => {
        const page = searchPage(base);
        page.input.handlers.focus();
        page.type('Getting Started');
        page.type('Installing');
        assert.equal(page.requests.length, 1);
        assert.equal(page.requests[0].url, base + 'assets/search-index.json');
        assert.match(page.results.firstChild.textContent, /正在加载/);
        page.requests[0].resolve({ ok: true, json: async () => [entry] });
        await setImmediate();
        assert.equal(page.href(), base + 'guide/start#install');
        page.type('Getting Started');
        await setImmediate();
        assert.equal(page.href(), base + 'guide/start');
    });
}

test('finds lead text, standalone headings, section bodies and code in a compact index', async () => {
    const page = searchPage('/manual/');
    page.type('起步指南');
    page.requests[0].resolve({ ok: true, json: async () => [{
        ...entry, sections: [
            ...entry.sections,
            { heading: '系统配置', anchor: 'settings', content: '' },
            { heading: 'Types', anchor: 'types', content: 'fn demo() -> Vec<T>' }
        ]
    }] });
    await setImmediate();
    assert.equal(page.href(), '/manual/guide/start');
    for (const [query, anchor] of [
        ['系统配置', 'settings'], ['Download Novel', 'install'], ['Vec<T>', 'types']
    ]) {
        page.type(query);
        await setImmediate();
        assert.equal(page.href(), '/manual/guide/start#' + anchor);
    }
});

test('distinguishes a failed index from an empty result and retries the next query', async () => {
    const page = searchPage('/manual');
    page.type('Installing');
    page.requests[0].resolve({ ok: false, status: 503 });
    await setImmediate();
    assert.match(page.results.firstChild.textContent, /失败/);
    page.type('zzzz');
    assert.equal(page.requests.length, 2);
    page.requests[1].resolve({ ok: true, json: async () => [entry] });
    await setImmediate();
    assert.match(page.results.firstChild.textContent, /没有匹配结果/);
});
