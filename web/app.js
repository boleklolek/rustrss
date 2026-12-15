const state = {
  version: '',
  status: '',
  groups: [],
  articles: [],
  marks: {},
  selectedTree: { type: 'all' },
  selectedArticleId: null,
  collapsedTopics: new Set(),
  viewFilter: 'all',
  searchQuery: '',
  topicDialogContext: null,
};

const els = {
  versionBadge: document.getElementById('versionBadge'),
  searchInput: document.getElementById('searchInput'),
  viewSelect: document.getElementById('viewSelect'),
  addFeedBtn: document.getElementById('addFeedBtn'),
  markAllBtn: document.getElementById('markAllBtn'),
  syncBtn: document.getElementById('syncBtn'),
  helpBtn: document.getElementById('helpBtn'),
  treeContainer: document.getElementById('treeContainer'),
  articlesHeading: document.getElementById('articlesHeading'),
  articlesContainer: document.getElementById('articlesContainer'),
  previewContainer: document.getElementById('previewContainer'),
  statusText: document.getElementById('statusText'),
  countersPill: document.getElementById('countersPill'),
  addFeedDialog: document.getElementById('addFeedDialog'),
  addFeedForm: document.getElementById('addFeedForm'),
  feedUrlInput: document.getElementById('feedUrlInput'),
  feedTopicInput: document.getElementById('feedTopicInput'),
  cancelAddFeed: document.getElementById('cancelAddFeed'),
  topicDialog: document.getElementById('topicDialog'),
  topicForm: document.getElementById('topicForm'),
  topicDialogTitle: document.getElementById('topicDialogTitle'),
  topicLabelText: document.getElementById('topicLabelText'),
  topicNameInput: document.getElementById('topicNameInput'),
  cancelTopic: document.getElementById('cancelTopic'),
  helpDialog: document.getElementById('helpDialog'),
  closeHelp: document.getElementById('closeHelp'),
};

function setupLightDismiss(dialog) {
  if (!('closedBy' in HTMLDialogElement.prototype)) {
    dialog.addEventListener('click', (event) => {
      if (event.target !== dialog) return;
      const rect = dialog.getBoundingClientRect();
      const inside =
        rect.top <= event.clientY &&
        event.clientY <= rect.top + rect.height &&
        rect.left <= event.clientX &&
        event.clientX <= rect.left + rect.width;
      if (!inside) dialog.close();
    });
  }
}

[els.addFeedDialog, els.topicDialog, els.helpDialog].forEach(setupLightDismiss);

function shortLabel(url) {
  return url.replace(/^https?:\/\//, '').replace(/\/$/, '');
}

function getMark(id) {
  return state.marks[id] || { read: false, saved: false, important: false };
}

function matchesViewFilter(mark) {
  switch (state.viewFilter) {
    case 'unread': return !mark.read;
    case 'important': return mark.important;
    case 'saved': return mark.saved;
    case 'read': return mark.read;
    default: return true;
  }
}

function getFilteredArticles() {
  const q = state.searchQuery.trim().toLowerCase();
  let allowedUrls = null;

  if (state.selectedTree.type === 'topic') {
    const grp = state.groups.find((g) => g.topic === state.selectedTree.topic);
    allowedUrls = new Set(grp ? grp.feeds : []);
  } else if (state.selectedTree.type === 'feed') {
    allowedUrls = new Set([state.selectedTree.url]);
  }

  return state.articles.filter((art) => {
    if (allowedUrls && !allowedUrls.has(art.feed_url)) return false;
    if (!matchesViewFilter(getMark(art.id))) return false;
    if (q) {
      const hay = `${art.title} ${art.feed_title}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}

async function apiPost(path, body = {}) {
  const res = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  return res.json();
}

async function fetchState() {
  try {
    const res = await fetch('/api/state');
    const data = await res.json();
    state.version = data.version || '';
    state.status = data.status || '';
    state.groups = data.groups || [];
    state.articles = data.articles || [];
    state.marks = data.marks || {};
    render();
  } catch (err) {
    els.statusText.textContent = 'Error de conexión con el demonio local.';
  }
}

function renderTree(unreadByFeed, totalUnread) {
  els.treeContainer.replaceChildren();

  const allRow = document.createElement('div');
  allRow.className = 'tree-row' + (state.selectedTree.type === 'all' ? ' active' : '');
  const allLabel = document.createElement('span');
  allLabel.textContent = `★ Todos (${totalUnread})`;
  allRow.appendChild(allLabel);
  allRow.addEventListener('click', () => {
    state.selectedTree = { type: 'all' };
    render();
  });
  els.treeContainer.appendChild(allRow);

  for (const grp of state.groups) {
    const collapsed = state.collapsedTopics.has(grp.topic);
    const topicUnread = grp.feeds.reduce((acc, u) => acc + (unreadByFeed.get(u) || 0), 0);

    const topicRow = document.createElement('div');
    topicRow.className =
      'tree-row' +
      (state.selectedTree.type === 'topic' && state.selectedTree.topic === grp.topic ? ' active' : '');

    const title = document.createElement('span');
    title.textContent = `${collapsed ? '▸' : '▾'} ${grp.topic} (${topicUnread})`;
    title.addEventListener('click', () => {
      if (state.selectedTree.type === 'topic' && state.selectedTree.topic === grp.topic) {
        if (collapsed) state.collapsedTopics.delete(grp.topic);
        else state.collapsedTopics.add(grp.topic);
      } else {
        state.selectedTree = { type: 'topic', topic: grp.topic };
      }
      render();
    });

    const actions = document.createElement('span');
    actions.className = 'tree-actions';

    const editBtn = document.createElement('button');
    editBtn.type = 'button';
    editBtn.className = 'icon-btn';
    editBtn.textContent = '✎';
    editBtn.title = 'Renombrar categoría';
    editBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      state.topicDialogContext = { mode: 'rename-topic', oldTopic: grp.topic };
      els.topicDialogTitle.textContent = `Renombrar '${grp.topic}'`;
      els.topicLabelText.textContent = 'Nuevo nombre de la categoría';
      els.topicNameInput.value = grp.topic;
      els.topicDialog.showModal();
    });

    const delBtn = document.createElement('button');
    delBtn.type = 'button';
    delBtn.className = 'icon-btn';
    delBtn.textContent = '✕';
    delBtn.title = 'Eliminar categoría y sus feeds';
    delBtn.addEventListener('click', async (e) => {
      e.stopPropagation();
      if (!confirm(`¿Eliminar categoría '${grp.topic}' y sus ${grp.feeds.length} feed(s)?`)) return;
      await apiPost('/api/feeds/delete', { urls: grp.feeds });
      if (state.selectedTree.topic === grp.topic) state.selectedTree = { type: 'all' };
      await fetchState();
    });

    actions.append(editBtn, delBtn);
    topicRow.append(title, actions);
    els.treeContainer.appendChild(topicRow);

    if (!collapsed) {
      for (const url of grp.feeds) {
        const uCount = unreadByFeed.get(url) || 0;
        const feedRow = document.createElement('div');
        feedRow.className =
          'tree-row feed-row' +
          (state.selectedTree.type === 'feed' && state.selectedTree.url === url ? ' active' : '');

        const fLabel = document.createElement('span');
        fLabel.textContent = uCount > 0 ? `${shortLabel(url)} (${uCount})` : shortLabel(url);

        const fActions = document.createElement('span');
        fActions.className = 'tree-actions';

        const moveBtn = document.createElement('button');
        moveBtn.type = 'button';
        moveBtn.className = 'icon-btn';
        moveBtn.textContent = '⇄';
        moveBtn.title = 'Cambiar categoría/tag';
        moveBtn.addEventListener('click', (e) => {
          e.stopPropagation();
          state.topicDialogContext = { mode: 'move-feed', url };
          els.topicDialogTitle.textContent = `Categoría para ${shortLabel(url)}`;
          els.topicLabelText.textContent = 'Tema / Categoría';
          els.topicNameInput.value = grp.topic;
          els.topicDialog.showModal();
        });

        const fDelBtn = document.createElement('button');
        fDelBtn.type = 'button';
        fDelBtn.className = 'icon-btn';
        fDelBtn.textContent = '✕';
        fDelBtn.title = 'Eliminar feed';
        fDelBtn.addEventListener('click', async (e) => {
          e.stopPropagation();
          if (!confirm(`¿Eliminar feed '${url}'?`)) return;
          await apiPost('/api/feeds/delete', { urls: [url] });
          if (state.selectedTree.url === url) state.selectedTree = { type: 'all' };
          await fetchState();
        });

        fActions.append(moveBtn, fDelBtn);
        feedRow.append(fLabel, fActions);
        feedRow.addEventListener('click', () => {
          state.selectedTree = { type: 'feed', url, topic: grp.topic };
          render();
        });
        els.treeContainer.appendChild(feedRow);
      }
    }
  }
}

function renderArticles(filtered) {
  els.articlesHeading.textContent = `Artículos (${filtered.length})`;
  els.articlesContainer.replaceChildren();

  if (filtered.length === 0) {
    const empty = document.createElement('p');
    empty.className = 'muted';
    empty.style.padding = '0.75rem';
    empty.textContent = 'No hay artículos para el filtro actual.';
    els.articlesContainer.appendChild(empty);
    return;
  }

  for (const art of filtered) {
    const mark = getMark(art.id);
    const row = document.createElement('div');
    row.className =
      'article-row' +
      (mark.read ? ' read' : '') +
      (state.selectedArticleId === art.id ? ' active' : '');

    const title = document.createElement('div');
    title.className = 'article-title';
    const prefix = `${mark.important ? '★ ' : ''}${mark.saved ? '⚑ ' : ''}${mark.read ? '✓ ' : '● '}`;
    title.textContent = prefix + art.title;

    const meta = document.createElement('div');
    meta.className = 'article-meta';
    meta.textContent = `${art.feed_title} • ${art.published}`;

    row.append(title, meta);
    row.addEventListener('click', () => {
      state.selectedArticleId = art.id;
      render();
    });
    els.articlesContainer.appendChild(row);
  }
}

function renderPreview(art) {
  els.previewContainer.replaceChildren();
  if (!art) {
    const p = document.createElement('p');
    p.className = 'muted';
    p.textContent = 'Selecciona un artículo para leer su resumen.';
    els.previewContainer.appendChild(p);
    return;
  }

  const mark = getMark(art.id);

  const h2 = document.createElement('h2');
  h2.className = 'preview-title';
  h2.textContent = art.title;

  const meta = document.createElement('div');
  meta.className = 'preview-meta';
  const line1 = document.createElement('span');
  line1.textContent = `Fuente: ${art.feed_title}  •  Fecha: ${art.published}`;
  const link = document.createElement('a');
  link.href = art.link;
  link.target = '_blank';
  link.rel = 'noopener noreferrer';
  link.textContent = art.link;
  link.addEventListener('click', () => toggleMark(art.id, 'read', true));
  meta.append(line1, link);

  const actions = document.createElement('div');
  actions.className = 'preview-actions';

  const openBtn = document.createElement('button');
  openBtn.type = 'button';
  openBtn.className = 'primary';
  openBtn.textContent = 'Abrir artículo';
  openBtn.addEventListener('click', async () => {
    await toggleMark(art.id, 'read', true);
    window.open(art.link, '_blank', 'noopener,noreferrer');
  });

  const readBtn = document.createElement('button');
  readBtn.type = 'button';
  readBtn.textContent = mark.read ? 'Marcar por leer' : 'Marcar leído ✓';
  readBtn.addEventListener('click', () => toggleMark(art.id, 'read'));

  const impBtn = document.createElement('button');
  impBtn.type = 'button';
  impBtn.textContent = mark.important ? '★ Importante' : '☆ Importante';
  impBtn.addEventListener('click', () => toggleMark(art.id, 'important'));

  const saveBtn = document.createElement('button');
  saveBtn.type = 'button';
  saveBtn.textContent = mark.saved ? '⚑ Guardado' : '⚐ Por leer';
  saveBtn.addEventListener('click', () => toggleMark(art.id, 'saved'));

  actions.append(openBtn, readBtn, impBtn, saveBtn);

  const summary = document.createElement('p');
  summary.textContent = art.summary || '(Sin resumen disponible — abre el enlace original).';

  els.previewContainer.append(h2, meta, actions, summary);
}

async function toggleMark(id, field, forceTrue = false) {
  await apiPost('/api/marks/toggle', { id, field, force_true: forceTrue });
  await fetchState();
}

function render() {
  els.versionBadge.textContent = state.version;
  els.statusText.textContent = state.status;

  const unreadByFeed = new Map();
  let totalUnread = 0;
  let totalImportant = 0;
  let totalSaved = 0;

  for (const art of state.articles) {
    const m = getMark(art.id);
    if (!m.read) {
      totalUnread++;
      unreadByFeed.set(art.feed_url, (unreadByFeed.get(art.feed_url) || 0) + 1);
    }
    if (m.important) totalImportant++;
    if (m.saved) totalSaved++;
  }

  els.countersPill.textContent = `Por leer: ${totalUnread} | ★ ${totalImportant} | ⚑ ${totalSaved}`;

  const filtered = getFilteredArticles();
  if (!filtered.some((a) => a.id === state.selectedArticleId)) {
    state.selectedArticleId = filtered.length > 0 ? filtered[0].id : null;
  }

  renderTree(unreadByFeed, totalUnread);
  renderArticles(filtered);
  renderPreview(filtered.find((a) => a.id === state.selectedArticleId) || null);
}

els.searchInput.addEventListener('input', (e) => {
  state.searchQuery = e.target.value;
  render();
});

els.viewSelect.addEventListener('change', (e) => {
  state.viewFilter = e.target.value;
  render();
});

els.addFeedBtn.addEventListener('click', () => {
  els.feedUrlInput.value = '';
  els.feedTopicInput.value =
    state.selectedTree.topic || '';
  els.addFeedDialog.showModal();
});

els.cancelAddFeed.addEventListener('click', () => els.addFeedDialog.close());

els.addFeedForm.addEventListener('submit', async (e) => {
  e.preventDefault();
  const url = els.feedUrlInput.value.trim();
  const topic = els.feedTopicInput.value.trim() || 'General';
  if (!url) return;
  const res = await apiPost('/api/feeds/add', { url, topic });
  if (!res.ok) alert(res.error || 'No se pudo agregar el feed');
  els.addFeedDialog.close();
  await fetchState();
});

els.cancelTopic.addEventListener('click', () => els.topicDialog.close());

els.topicForm.addEventListener('submit', async (e) => {
  e.preventDefault();
  const val = els.topicNameInput.value.trim();
  if (!state.topicDialogContext) return;
  if (state.topicDialogContext.mode === 'rename-topic') {
    await apiPost('/api/feeds/rename-topic', {
      old_topic: state.topicDialogContext.oldTopic,
      new_topic: val,
    });
  } else if (state.topicDialogContext.mode === 'move-feed') {
    await apiPost('/api/feeds/move-topic', {
      url: state.topicDialogContext.url,
      new_topic: val || 'General',
    });
  }
  els.topicDialog.close();
  await fetchState();
});

els.markAllBtn.addEventListener('click', async () => {
  const ids = getFilteredArticles().map((a) => a.id);
  if (ids.length === 0) return;
  await apiPost('/api/marks/all-read', { ids });
  await fetchState();
});

els.syncBtn.addEventListener('click', async () => {
  await apiPost('/api/refresh');
  await fetchState();
});

els.helpBtn.addEventListener('click', () => els.helpDialog.showModal());
els.closeHelp.addEventListener('click', () => els.helpDialog.close());

document.addEventListener('keydown', async (e) => {
  const tag = document.activeElement?.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') {
    if (e.key === 'Escape') document.activeElement.blur();
    return;
  }
  if (els.addFeedDialog.open || els.topicDialog.open || els.helpDialog.open) return;

  const filtered = getFilteredArticles();
  const idx = filtered.findIndex((a) => a.id === state.selectedArticleId);

  if (e.key === 'j' || e.key === 'ArrowDown') {
    if (filtered.length > 0) {
      const next = Math.min(idx + 1, filtered.length - 1);
      state.selectedArticleId = filtered[next].id;
      render();
    }
  } else if (e.key === 'k' || e.key === 'ArrowUp') {
    if (filtered.length > 0) {
      const prev = Math.max(idx - 1, 0);
      state.selectedArticleId = filtered[prev].id;
      render();
    }
  } else if (e.key === 'o' || e.key === 'Enter') {
    const art = filtered[idx];
    if (art) {
      await toggleMark(art.id, 'read', true);
      window.open(art.link, '_blank', 'noopener,noreferrer');
    }
  } else if (e.key === 'm' && filtered[idx]) {
    await toggleMark(filtered[idx].id, 'read');
  } else if (e.key === 'i' && filtered[idx]) {
    await toggleMark(filtered[idx].id, 'important');
  } else if (e.key === 's' && filtered[idx]) {
    await toggleMark(filtered[idx].id, 'saved');
  } else if (e.key === '/') {
    e.preventDefault();
    els.searchInput.focus();
  } else if (e.key === 'r') {
    await apiPost('/api/refresh');
    await fetchState();
  } else if (e.key === '?') {
    els.helpDialog.showModal();
  }
});

fetchState();
setInterval(fetchState, 4000);
