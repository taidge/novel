// ========== Theme Toggle ==========
function toggleTheme() {
    const html = document.documentElement;
    const current = html.getAttribute('data-theme');
    const next = current === 'dark' ? 'light' : 'dark';
    html.setAttribute('data-theme', next);
    localStorage.setItem('novel-theme', next);
    // Update aria-pressed on theme toggle button
    const btn = document.querySelector('.theme-toggle');
    if (btn) btn.setAttribute('aria-pressed', next === 'dark' ? 'true' : 'false');
}

// Restore saved theme
(function() {
    const saved = localStorage.getItem('novel-theme');
    if (saved) {
        document.documentElement.setAttribute('data-theme', saved);
    } else if (window.matchMedia('(prefers-color-scheme: dark)').matches) {
        document.documentElement.setAttribute('data-theme', 'dark');
    }
    // Set initial aria-pressed
    requestAnimationFrame(function() {
        const btn = document.querySelector('.theme-toggle');
        if (btn) {
            const theme = document.documentElement.getAttribute('data-theme');
            btn.setAttribute('aria-pressed', theme === 'dark' ? 'true' : 'false');
        }
    });
})();

// ========== Banner Dismiss ==========
function dismissBanner() {
    const banner = document.getElementById('site-banner');
    if (banner) {
        banner.classList.add('dismissed');
        sessionStorage.setItem('novel-banner-dismissed', '1');
    }
}
(function() {
    if (sessionStorage.getItem('novel-banner-dismissed') === '1') {
        const banner = document.getElementById('site-banner');
        if (banner) banner.classList.add('dismissed');
    }
})();

// ========== Mobile Sidebar Toggle ==========
function toggleSidebar() {
    var button = document.querySelector('.sidebar-toggle');
    if (!button) return;
    var sidebar = document.getElementById('sidebar');
    var menu = sidebar || document.getElementById('site-navigation');
    if (!menu) return;
    var open = button.getAttribute('aria-expanded') !== 'true';
    button.setAttribute('aria-controls', menu.id);
    button.setAttribute('aria-expanded', String(open));
    menu.classList.toggle('open', open);
    document.body.classList.toggle('sidebar-open', open);
    if (open) {
        var first = menu.querySelector('input, a[href], button');
        if (first) first.focus();
    } else {
        button.focus();
    }
}

(function() {
    var button = document.querySelector('.sidebar-toggle');
    if (!button) return;
    var sidebar = document.getElementById('sidebar');
    var nav = document.getElementById('site-navigation');
    if (!sidebar && (!nav || !nav.querySelector('a'))) { button.hidden = true; return; }
    var inner = sidebar && sidebar.querySelector('.sidebar-inner');
    if (inner && nav && nav.children.length) {
        var links = nav.cloneNode(true);
        links.removeAttribute('id');
        links.className = 'mobile-site-links';
        inner.prepend(links);
    }
    button.setAttribute('aria-controls', sidebar ? sidebar.id : nav.id);
    document.addEventListener('keydown', function(event) {
        if (button.getAttribute('aria-expanded') !== 'true') return;
        if (event.key === 'Escape') {
            event.preventDefault();
            toggleSidebar();
        } else if (event.key === 'Tab') {
            var links = Array.from((sidebar || nav).querySelectorAll('a[href], button, input, select'))
                .filter(function(el) { return !el.disabled && el.getClientRects().length; });
            var first = links[0], last = links[links.length - 1];
            if (!event.shiftKey && document.activeElement === last ||
                event.shiftKey && document.activeElement === first) {
                event.preventDefault();
                button.focus();
            } else if (document.activeElement === button && first) {
                event.preventDefault();
                (event.shiftKey ? last : first).focus();
            }
        }
    });
    window.matchMedia('(max-width: 768px)').addEventListener('change', function() {
        if (button.getAttribute('aria-expanded') === 'true') toggleSidebar();
    });
})();

// ========== Page Progress Indicator ==========
(function() {
    const progress = document.getElementById('doc-progress');
    if (!progress) return;

    function updateProgress() {
        const docHeight = document.documentElement.scrollHeight - window.innerHeight;
        if (docHeight <= 0) { progress.style.width = '0'; return; }
        const pct = Math.min(100, (window.scrollY / docHeight) * 100);
        progress.style.width = pct + '%';
    }

    window.addEventListener('scroll', updateProgress, { passive: true });
    updateProgress();
})();

// ========== TOC Active State ==========
(function() {
    const tocLinks = document.querySelectorAll('.toc-item a');
    if (tocLinks.length === 0) return;

    const headings = [];
    tocLinks.forEach(function(link) {
        const id = link.getAttribute('href');
        if (id) {
            const el = document.getElementById(id.slice(1));
            if (el) headings.push({ el: el, link: link });
        }
    });

    function updateActive() {
        var current = null;
        for (var i = 0; i < headings.length; i++) {
            if (headings[i].el.getBoundingClientRect().top <= 100) {
                current = headings[i].el;
            }
        }
        tocLinks.forEach(function(l) { l.classList.remove('active'); });
        if (current) {
            for (var j = 0; j < headings.length; j++) {
                if (headings[j].el === current) {
                    headings[j].link.classList.add('active');
                    break;
                }
            }
        }
    }

    window.addEventListener('scroll', updateActive, { passive: true });
    updateActive();
})();

// ========== Search with Fuzzy Matching & Section-Level Results ==========
(function() {
    var input = document.getElementById('search-input');
    var results = document.getElementById('search-results');
    if (!input || !results) return;

    var searchIndex = null;
    var focusedIdx = -1;
    var debounceTimer = null;

    var indexRequest = null;
    var revision = 0;
    var meta = document.querySelector('meta[name="novel-base"]');
    var prefix = (meta && meta.content || '').replace(/^\/+|\/+$/g, '');
    var base = prefix ? '/' + prefix + '/' : '/';
    var grams = new Map();
    var chinese = /^zh(?:-|$)/i.test(document.documentElement.lang);

    function loadIndex() {
        if (!indexRequest) {
            indexRequest = fetch(base + 'assets/search-index.json')
                .then(function(response) {
                    if (!response.ok) throw new Error('HTTP ' + response.status);
                    return response.json();
                })
                .then(function(data) { searchIndex = data; })
                .catch(function(error) { indexRequest = null; throw error; });
        }
        return indexRequest;
    }

    function bigrams(text) {
        var result = new Set();
        for (var i = 0; i < text.length - 1; i++) result.add(text.slice(i, i + 2));
        return result;
    }

    function fuzzyMatch(text, queryGrams, threshold) {
        var candidate = grams.get(text);
        if (!candidate) {
            candidate = bigrams(text);
            grams.set(text, candidate);
        }
        if (!queryGrams.size || Math.min(candidate.size, queryGrams.size) <=
            threshold * Math.max(candidate.size, queryGrams.size)) return false;
        var common = 0;
        queryGrams.forEach(function(pair) { if (candidate.has(pair)) common++; });
        return common > threshold * (queryGrams.size + candidate.size - common);
    }

    function clearNode(el) {
        while (el.firstChild) el.removeChild(el.firstChild);
    }

    function asSearchText(value) {
        return value == null ? '' : String(value);
    }

    function appendHighlighted(parent, text, query) {
        text = asSearchText(text);
        query = asSearchText(query);
        if (!query) {
            parent.appendChild(document.createTextNode(text));
            return;
        }
        var idx = text.toLowerCase().indexOf(query.toLowerCase());
        if (idx < 0) {
            parent.appendChild(document.createTextNode(text));
            return;
        }
        parent.appendChild(document.createTextNode(text.slice(0, idx)));
        var mark = document.createElement('mark');
        mark.textContent = text.slice(idx, idx + query.length);
        parent.appendChild(mark);
        parent.appendChild(document.createTextNode(text.slice(idx + query.length)));
    }

    function safeSearchHref(routePath, anchor) {
        var path = asSearchText(routePath);
        if (path.charAt(0) !== '/' || path.indexOf('//') === 0 || path.includes('\\') || /[\u0000-\u001f\u007f]/.test(path)) {
            return '#';
        }
        if (anchor) {
            path += '#' + encodeURIComponent(asSearchText(anchor).replace(/[\u0000-\u001f\u007f#\s]/g, ''));
        }
        return base + path.slice(1);
    }

    function resultLink(href, idx) {
        var link = document.createElement('a');
        link.href = href;
        link.className = 'search-result-item';
        link.dataset.idx = String(idx);
        link.style.display = 'block';
        link.style.color = 'inherit';
        link.style.textDecoration = 'none';
        return link;
    }

    function search(query) {
        if (!searchIndex || !query) return [];
        var q = query.toLowerCase();
        var queryGrams = bigrams(q);
        var results = [];

        for (var i = 0; i < searchIndex.length; i++) {
            var item = searchIndex[i];
            var score = 0;

            // Title matching
            if (item.title.toLowerCase().indexOf(q) >= 0) score += 20;
            else if (fuzzyMatch(item.title.toLowerCase(), queryGrams, 0.3)) score += 12;

            // Section-level matching
            var matchedSections = [];
            if (item.sections) {
                for (var s = 0; s < item.sections.length; s++) {
                    var sec = item.sections[s];
                    var secScore = 0;
                    if (sec.heading.toLowerCase().indexOf(q) >= 0) secScore += 8;
                    else if (fuzzyMatch(sec.heading.toLowerCase(), queryGrams, 0.3)) secScore += 5;
                    if (sec.content.toLowerCase().indexOf(q) >= 0) secScore += 2;
                    else if (fuzzyMatch(sec.content.substring(0, 200).toLowerCase(), queryGrams, 0.2)) secScore += 1;
                    if (secScore > 0) {
                        // Only two section links are rendered per page.
                        var match = { section: sec, score: secScore };
                        if (!matchedSections.length || secScore > matchedSections[0].score) {
                            matchedSections.unshift(match);
                            if (matchedSections.length > 2) matchedSections.pop();
                        } else if (matchedSections.length < 2 || secScore > matchedSections[1].score) {
                            matchedSections[1] = match;
                        }
                        score += secScore;
                    }
                }
            }

            // The lead lives outside sections. Never reconstruct a second
            // copy of the full page to search its opening paragraphs.
            if (item.content.toLowerCase().indexOf(q) >= 0) score += 2;

            if (score > 0) {
                results.push({
                    item: item,
                    score: score,
                    sections: matchedSections
                });
            }
        }

        results.sort(function(a, b) { return b.score - a.score; });
        return results.slice(0, 10);
    }

    function renderStatus(message) {
        focusedIdx = -1;
        clearNode(results);
        var status = document.createElement('div');
        status.className = 'search-result-item';
        status.textContent = message;
        results.appendChild(status);
        results.classList.add('active');
    }

    function renderResults(scored, query) {
        focusedIdx = -1;
        clearNode(results);
        if (scored.length === 0) {
            renderStatus(chinese ? '没有匹配结果' : 'No results');
        } else {
            var fragment = document.createDocumentFragment();
            var idx = 0;
            for (var i = 0; i < scored.length; i++) {
                var item = scored[i].item;
                var sections = scored[i].sections;

                if (sections.length > 0) {
                    // Show section-level results
                    for (var s = 0; s < Math.min(sections.length, 2); s++) {
                        var sec = sections[s].section;
                        var preview = getPreview(sec.content, query);
                        var sectionLink = resultLink(safeSearchHref(item.route_path, sec.anchor), idx);
                        var sectionTitle = document.createElement('div');
                        sectionTitle.className = 'search-result-title';
                        appendHighlighted(sectionTitle, item.title, query);
                        sectionLink.appendChild(sectionTitle);
                        var sectionHeading = document.createElement('div');
                        sectionHeading.className = 'search-result-section';
                        appendHighlighted(sectionHeading, sec.heading, query);
                        sectionLink.appendChild(sectionHeading);
                        if (preview) {
                            var sectionPreview = document.createElement('div');
                            sectionPreview.className = 'search-result-preview';
                            appendHighlighted(sectionPreview, preview, query);
                            sectionLink.appendChild(sectionPreview);
                        }
                        fragment.appendChild(sectionLink);
                        idx++;
                    }
                } else {
                    // Page-level result
                    var preview = getPreview(item.content, query);
                    var pageLink = resultLink(safeSearchHref(item.route_path), idx);
                    var pageTitle = document.createElement('div');
                    pageTitle.className = 'search-result-title';
                    appendHighlighted(pageTitle, item.title, query);
                    pageLink.appendChild(pageTitle);
                    if (preview) {
                        var pagePreview = document.createElement('div');
                        pagePreview.className = 'search-result-preview';
                        appendHighlighted(pagePreview, preview, query);
                        pageLink.appendChild(pagePreview);
                    }
                    fragment.appendChild(pageLink);
                    idx++;
                }
            }
            results.appendChild(fragment);
        }
        results.classList.add('active');
    }

    function getPreview(content, query) {
        content = asSearchText(content);
        var q = query.toLowerCase();
        var idx = content.toLowerCase().indexOf(q);
        if (idx < 0) return '';
        var start = Math.max(0, idx - 40);
        var end = Math.min(content.length, idx + 60);
        var preview = (start > 0 ? '...' : '') + content.slice(start, end) + (end < content.length ? '...' : '');
        return preview;
    }

    function setFocus(idx) {
        var items = results.querySelectorAll('.search-result-item[data-idx]');
        items.forEach(function(el) { el.classList.remove('focused'); });
        if (idx >= 0 && idx < items.length) {
            focusedIdx = idx;
            items[idx].classList.add('focused');
            items[idx].scrollIntoView({ block: 'nearest' });
        }
    }

    function updateSearch() {
        var current = ++revision;
        clearTimeout(debounceTimer);
        var query = input.value.trim();
        if (!query) {
            results.classList.remove('active');
            clearNode(results);
            return;
        }
        debounceTimer = setTimeout(function() {
            if (!searchIndex) renderStatus(chinese ? '正在加载搜索索引…' : 'Loading search index…');
            loadIndex().then(function() {
                if (revision === current) renderResults(search(query), query);
            }).catch(function() {
                if (revision === current) renderStatus(chinese ? '搜索索引加载失败，请重新输入以重试。' :
                    'Could not load search. Type again to retry.');
            });
        }, 150);
    }

    function closeResults() {
        revision++;
        clearTimeout(debounceTimer);
        results.classList.remove('active');
        focusedIdx = -1;
    }

    input.addEventListener('focus', function() {
        if (input.value.trim()) updateSearch();
        else loadIndex().catch(function() { /* Retry when a query is entered. */ });
    });
    input.addEventListener('input', updateSearch);

    input.addEventListener('keydown', function(e) {
        var items = results.querySelectorAll('.search-result-item[data-idx]');
        var count = items.length;

        if (e.key === 'ArrowDown') {
            e.preventDefault();
            setFocus(focusedIdx < count - 1 ? focusedIdx + 1 : 0);
        } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            setFocus(focusedIdx > 0 ? focusedIdx - 1 : count - 1);
        } else if (e.key === 'Enter' && focusedIdx >= 0) {
            e.preventDefault();
            var focused = items[focusedIdx];
            if (focused) window.location.href = focused.getAttribute('href');
        } else if (e.key === 'Escape') {
            closeResults();
            input.blur();
        }
    });

    // Global keyboard shortcut: / to focus search
    document.addEventListener('keydown', function(e) {
        if (e.key === '/' && document.activeElement !== input && !['INPUT', 'TEXTAREA'].includes(document.activeElement.tagName)) {
            e.preventDefault();
            var toggle = document.querySelector('.sidebar-toggle');
            if (toggle && toggle.offsetWidth && toggle.getAttribute('aria-expanded') !== 'true') toggleSidebar();
            input.focus();
        }
    });

    document.addEventListener('click', function(e) {
        if (!e.target.closest('.search-box')) {
            closeResults();
        }
    });
})();

// ========== Copy Button Feedback ==========
document.addEventListener('click', function(e) {
    var btn = e.target.closest('.copy-btn');
    if (btn) {
        var orig = btn.textContent;
        btn.textContent = 'Copied!';
        setTimeout(function() { btn.textContent = orig; }, 1500);
    }
});

// ========== Copy Heading Link ==========
document.addEventListener('click', function(e) {
    var anchor = e.target.closest('.header-anchor');
    if (!anchor) return;
    e.preventDefault();
    var url = window.location.origin + window.location.pathname + anchor.getAttribute('href');
    navigator.clipboard.writeText(url).then(function() {
        var tooltip = document.createElement('span');
        tooltip.textContent = 'Link copied!';
        tooltip.style.cssText = 'position:absolute;background:var(--bg-tertiary,#333);color:var(--text-primary,#fff);padding:4px 8px;border-radius:4px;font-size:12px;white-space:nowrap;pointer-events:none;z-index:1000;';
        anchor.style.position = 'relative';
        anchor.appendChild(tooltip);
        setTimeout(function() { tooltip.remove(); }, 1500);
    });
});

// ========== Tabs (WAI-ARIA Tabs Pattern) ==========
// Supports both `::: tabs` (class .tabs-container) and `::: code-group`
// (class .code-group). Keyboard navigation: Left/Right/Home/End cycle tabs
// inside the same tablist.

function _novelTabContainer(el) {
    return el.closest('.tabs-container, .code-group');
}

function _novelActivateTab(container, btn) {
    var tabId = btn.dataset.tab;
    container.querySelectorAll('.tab-btn').forEach(function(b) {
        var isActive = b === btn;
        b.classList.toggle('active', isActive);
        b.setAttribute('aria-selected', isActive ? 'true' : 'false');
        b.setAttribute('tabindex', isActive ? '0' : '-1');
    });
    container.querySelectorAll('.tab-panel').forEach(function(p) {
        var isActive = p.dataset.tab === tabId;
        p.classList.toggle('active', isActive);
        if (isActive) {
            p.removeAttribute('hidden');
        } else {
            p.setAttribute('hidden', '');
        }
    });
}

document.addEventListener('click', function(e) {
    var btn = e.target.closest('.tab-btn');
    if (!btn) return;
    var container = _novelTabContainer(btn);
    if (!container) return;
    _novelActivateTab(container, btn);
});

document.addEventListener('keydown', function(e) {
    var btn = e.target.closest('.tab-btn');
    if (!btn) return;
    var container = _novelTabContainer(btn);
    if (!container) return;
    var tabs = Array.from(container.querySelectorAll('.tab-btn'));
    var idx = tabs.indexOf(btn);
    if (idx < 0) return;
    var next = null;
    switch (e.key) {
        case 'ArrowLeft':  next = tabs[(idx - 1 + tabs.length) % tabs.length]; break;
        case 'ArrowRight': next = tabs[(idx + 1) % tabs.length]; break;
        case 'Home':       next = tabs[0]; break;
        case 'End':        next = tabs[tabs.length - 1]; break;
        default: return;
    }
    e.preventDefault();
    _novelActivateTab(container, next);
    next.focus();
});

// ========== Image Zoom ==========
document.addEventListener('click', function(e) {
    var img = e.target.closest('img.zoomable');
    if (!img) return;

    var overlay = document.createElement('div');
    overlay.className = 'image-zoom-overlay';
    var zoomed = document.createElement('img');
    zoomed.src = img.src;
    zoomed.alt = img.alt;
    overlay.appendChild(zoomed);
    document.body.appendChild(overlay);

    function onKey(ev) {
        if (ev.key === 'Escape') close();
    }
    function close() {
        overlay.remove();
        document.removeEventListener('keydown', onKey);
    }
    overlay.addEventListener('click', close);
    document.addEventListener('keydown', onKey);
});

// ========== Back to Top ==========
(function() {
    var btn = document.getElementById('back-to-top');
    if (!btn) return;

    window.addEventListener('scroll', function() {
        btn.classList.toggle('visible', window.scrollY > 300);
    }, { passive: true });
})();

// ========== Page Feedback ==========
(function() {
    var widgets = document.querySelectorAll('.page-feedback');
    if (widgets.length === 0) return;

    widgets.forEach(function(widget) {
        var key = 'novel-feedback:' + (widget.dataset.feedbackKey || location.pathname);
        var thanks = widget.querySelector('.page-feedback-thanks');
        var actions = widget.querySelector('.page-feedback-actions');

        if (localStorage.getItem(key)) {
            if (actions) actions.hidden = true;
            if (thanks) thanks.hidden = false;
        }

        widget.addEventListener('click', function(e) {
            var btn = e.target.closest('[data-feedback-value]');
            if (!btn) return;
            try {
                localStorage.setItem(key, btn.dataset.feedbackValue || 'sent');
            } catch (_) {}
            if (actions) actions.hidden = true;
            if (thanks) thanks.hidden = false;
        });
    });
})();


// Register the offline shell at the same scope for every built-in layout.
(function() {
    var manifest = document.querySelector('link[rel="manifest"]');
    if (!manifest || !('serviceWorker' in navigator)) return;
    var script = new URL('service-worker.js', manifest.href);
    window.addEventListener('load', function() {
        navigator.serviceWorker.register(script.href).catch(function(error) {
            console.warn('Service worker registration failed:', error);
        });
    });
})();
