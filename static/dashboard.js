'use strict';

// All account data is untrusted. Build DOM nodes instead of parsing template strings.
const byId = id => document.getElementById(id);
const csrf = document.querySelector('meta[name="agent-manager-token"]').content;
const model = { accounts: null, current: null, demo: false, busy: false, stale: false, checked: null };
const search = byId('search'), filter = byId('filter'), sort = byId('sort');
const dialog = byId('dialog'), actions = byId('actions');
const labels = { '5h': '5 giờ', '7d': '7 ngày' };
const percent = new Intl.NumberFormat('vi-VN', { maximumFractionDigits: 2 });
const clock = new Intl.DateTimeFormat('vi-VN', { hour: '2-digit', minute: '2-digit', hour12: false });
const calendar = new Intl.DateTimeFormat('vi-VN', { day: '2-digit', month: '2-digit' });

function node(tag, cls = '', text = '') {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text) el.textContent = text;
  return el;
}
function icon(id) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const use = document.createElementNS(svg.namespaceURI, 'use');
  svg.classList.add('icon');
  svg.setAttribute('aria-hidden', 'true');
  use.setAttribute('href', '#i-' + id);
  svg.append(use);
  return svg;
}
function button(label, action, cls = '', symbol = '') {
  const btn = node('button', cls);
  if (symbol) btn.append(icon(symbol));
  if (cls.includes('icon-only')) {
    btn.title = label;
    btn.setAttribute('aria-label', label);
  } else btn.append(label);
  btn.addEventListener('click', action);
  return btn;
}
function readPref(key) {
  try { return localStorage.getItem('agent-manager.' + key); } catch { return null; }
}
function savePref(key, value) {
  try { localStorage.setItem('agent-manager.' + key, value); } catch { /* Private browsing */ }
}
let masked = readPref('masked') === 'yes';
let dark = (readPref('theme') || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')) === 'dark';
function appearance() {
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  const theme = byId('theme'), privacy = byId('privacy');
  theme.replaceChildren(icon(dark ? 'sun' : 'theme'));
  theme.title = dark ? 'Dùng giao diện sáng' : 'Dùng giao diện tối';
  theme.setAttribute('aria-label', theme.title);
  privacy.replaceChildren(icon(masked ? 'mask' : 'eye'), node('span', '', masked ? 'Hiện email' : 'Ẩn email'));
  privacy.setAttribute('aria-pressed', String(masked));
  privacy.title = masked ? 'Hiện email và ID' : 'Ẩn email và ID khi chia sẻ màn hình';
  search.placeholder = masked ? 'Tìm theo số hoặc gói' : 'Tìm theo email hoặc gói';
}
function nameOf(a) {
  return masked ? 'Tài khoản ' + (model.accounts.indexOf(a) + 1) : a.email || 'Chưa rõ email';
}
function planOf(a) {
  const plan = String(a.plan || 'unknown').toLowerCase();
  return plan === 'unknown' ? 'Chưa rõ gói' : plan[0].toUpperCase() + plan.slice(1);
}
function notify(id, message, action) {
  const dest = byId(id);
  dest.hidden = !message;
  dest.replaceChildren();
  if (!message) return;
  if (id !== 'feedback') dest.append(icon('alert'));
  dest.append(node('span', '', message));
  if (action) dest.append(action);
  if (id === 'feedback') dest.append(button('Đóng thông báo', () => notify(id), 'plain icon-only', 'close'));
}
function resetText(time) {
  const when = new Date(Number(time.dataset.reset) * 1000);
  if (!Number.isFinite(when.getTime())) return;
  const mins = Math.ceil((when.getTime() - Date.now()) / 60000);
  const days = Math.floor(mins / 1440), hours = Math.floor(mins / 60) % 24;
  let delay = days ? days + ' ngày' : '';
  if (hours) delay += ' ' + hours + ' giờ';
  if (!days && mins % 60) delay += ' ' + mins % 60 + ' phút';
  time.textContent = mins <= 0 ? 'Đến hạn · làm mới để kiểm tra' : 'Đặt lại sau ' + delay.trim();
  time.dateTime = when.toISOString();
  time.title = 'Đặt lại lúc ' + clock.format(when) + ', ' + calendar.format(when);
  if (time.parentNode.classList.contains('dial')) {
    time.append(node('span', 'exact', clock.format(when) + ' · ' + calendar.format(when)));
  }
}
function valueOf(q, key) {
  const v = q?.[key + '_remaining'];
  return Number.isFinite(v) && v >= 0 && v <= 100 ? v : null;
}
function hasIssue(a) {
  return Boolean(a.quota?.error) || a.quota?.allowed === false ||
    Object.keys(labels).every(key => valueOf(a.quota, key) === null);
}
function quota(q, key, main) {
  const box = node('div', main ? 'dial' : 'usage');
  const title = node('div', 'period');
  title.append(icon(key === '5h' ? 'clock' : 'calendar'), labels[key]);
  box.append(title);
  const v = valueOf(q, key);
  if (v === null) {
    box.append(node('span', 'unavailable', 'Chưa có dữ liệu'));
    return box;
  }
  if (v <= 20) box.classList.add(v === 0 ? 'spent' : 'low');
  const amount = node('div', 'amount');
  const numeric = v > 0 && v < 0.01 ? '<0,01' : percent.format(v);
  amount.append(node('strong', '', numeric + '%'));
  if (main) amount.append(node('span', '', 'còn lại'));
  const meter = node('div', 'quota-meter');
  meter.setAttribute('role', 'meter');
  meter.setAttribute('aria-label', 'Hạn mức còn lại trong ' + labels[key]);
  meter.setAttribute('aria-valuemin', '0');
  meter.setAttribute('aria-valuemax', '100');
  meter.setAttribute('aria-valuenow', String(v));
  meter.setAttribute('aria-valuetext', numeric + '%');
  meter.title = 'Đã dùng ' + percent.format(100 - v) + '%';

  // SVG keeps the fill full-height without relying on native meter shadows.
  const bar = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  bar.setAttribute('viewBox', '0 0 100 1');
  bar.setAttribute('preserveAspectRatio', 'none');
  bar.setAttribute('aria-hidden', 'true');
  const fill = document.createElementNS(bar.namespaceURI, 'rect');
  fill.setAttribute('width', String(v));
  fill.setAttribute('height', '1');
  bar.append(fill);
  meter.append(bar);
  box.append(amount, meter);
  const reset = node('time', 'remaining');
  const timestamp = q[key + '_reset_at'], fallback = q[key + '_reset'];
  reset.textContent = (!fallback || fallback === '--') ? 'Chưa rõ giờ đặt lại' : 'Đặt lại: ' + fallback;
  box.append(reset);
  if (Number.isFinite(timestamp)) {
    reset.dataset.reset = timestamp;
    resetText(reset);
  }
  return box;
}
function detailButton(a, compact = false) {
  return button(compact ? 'Chi tiết ' + nameOf(a) : 'Chi tiết', () => details(a),
    compact ? 'plain icon-only details' : 'quiet details', compact ? 'more' : '');
}
function issue(a) {
  const box = node('div', 'issue');
  box.append(icon('alert'), node('span', '', masked ? 'Không tải được hạn mức' : a.quota.error));
  box.append(button('Thử lại', load, 'plain needs-data'));
  return box;
}
function accountView(a, main) {
  const box = node(main ? 'div' : 'li', main ? 'current' : 'account');
  const profile = node('div', 'profile');
  const status = node('div', 'status');
  const name = node('bdi', 'name', nameOf(a));
  name.title = nameOf(a);
  const plan = node('span', 'plan', planOf(a));
  if (main) {
    status.append(node('span', 'live', 'Đang dùng'), plan);
    const tools = node('div', 'profile-tools');
    if (!a.saved) tools.append(button('Lưu phiên', () => confirmSave(a), 'quiet needs-data', 'save'));
    tools.append(detailButton(a), button('Tùy chọn reset', resetOptions, 'quiet'));
    profile.append(status, name, tools);
  } else {
    const avatar = node('span', 'avatar', masked ? String(model.accounts.indexOf(a) + 1) :
      Array.from(nameOf(a))[0].toLocaleUpperCase('vi'));
    avatar.setAttribute('aria-hidden', 'true');
    const info = node('div', 'identity');
    status.append(plan);
    info.append(name, status);
    profile.append(avatar, info);
  }
  if (!a.quota?.error && a.quota?.allowed === false) status.append(node('span', 'limit', 'Đã giới hạn'));
  box.append(profile);
  if (a.quota?.error) box.append(issue(a));
  else for (const key of Object.keys(labels)) box.append(quota(a.quota, key, main));
  if (!main) {
    const controls = node('div', 'controls');
    if (a.filename) controls.append(button('Chuyển', () => confirmSwitch(a), 'needs-data', 'switch'));
    controls.append(detailButton(a, true));
    box.append(controls);
  }
  return box;
}
function clearFilters() {
  filter.value = 'all';
  search.value = '';
  sort.value = 'name';
  renderList();
}
function renderList() {
  if (!model.accounts) return;
  const rest = model.accounts.filter(a => !a.is_active);
  byId('saved').hidden = !rest.length && !model.current;
  byId('filters').hidden = !rest.length;
  byId('list-title').textContent = model.current ? 'Tài khoản khác' : 'Tài khoản đã lưu';
  const q = search.value.trim().toLowerCase();
  const shown = rest.filter(a => {
    if (q && !(nameOf(a) + ' ' + planOf(a)).toLowerCase().includes(q)) return false;
    if (filter.value === 'low') return Object.keys(labels).some(key => (valueOf(a.quota, key) ?? 101) <= 20);
    if (filter.value === 'errors') return hasIssue(a);
    return true;
  }).sort((a, b) => {
    const k = sort.value;
    const delta = k === 'name' ? 0 : (valueOf(b.quota, k) ?? -1) - (valueOf(a.quota, k) ?? -1);
    return delta || nameOf(a).localeCompare(nameOf(b), 'vi', {numeric:true});
  });
  byId('count').textContent = shown.length === rest.length ? String(shown.length) : shown.length + '/' + rest.length;
  byId('rows').replaceChildren(...shown.map(a => accountView(a, false)));
  document.querySelector('.ledger-head').hidden = !shown.length;
  const empty = byId('empty');
  empty.hidden = Boolean(shown.length);
  if (!shown.length) {
    empty.replaceChildren(icon(rest.length ? 'search' : 'accounts'),
      node('p', '', rest.length ? 'Không tìm thấy tài khoản phù hợp.' : 'Bạn chỉ có một tài khoản trên máy này.'));
    if (rest.length) empty.append(button('Xóa bộ lọc', clearFilters));
    else empty.append(button('Thêm tài khoản', addAccount, 'needs-data', 'plus'));
  }
  lockControls();
}
function render() {
  if (!model.accounts) return;
  const active = byId('active');
  active.replaceChildren();
  if (model.current) active.append(accountView(model.current, true));
  else {
    const empty = node('div', 'empty welcome');
    empty.append(icon('accounts'), node('h2', '', model.accounts.length ? 'Chưa có phiên đang dùng' : 'Chưa có tài khoản'),
      node('p', '', model.accounts.length ? 'Chọn một tài khoản đã lưu bên dưới hoặc đăng nhập Codex.' :
        'Đăng nhập Codex để xem hạn mức và thời điểm đặt lại trên máy này.'),
      button('Đăng nhập Codex', confirmLogin, 'primary needs-data', 'plus'));
    if (model.demo) empty.lastChild.remove();
    active.append(empty);
  }
  renderList();
}

function modal(title, text) {
  byId('prompt').textContent = title;
  byId('description').textContent = text;
  byId('extra').replaceChildren();
  actions.replaceChildren(button('Hủy', () => dialog.close()));
  if (!dialog.open) dialog.showModal();
  byId('close').focus();
}
function resetOptions() {
  modal('Đặt lại hạn mức Codex', 'Agent Manager không tự đặt lại hạn mức. Hãy mở trang Usage và kiểm tra bạn đang đăng nhập đúng tài khoản cần reset.');
  const paths = node('ul', 'reset-paths');
  paths.append(
    node('li', '', 'Nếu có lượt reset được tặng, chọn Use reset và xem hạn mức được áp dụng trước khi xác nhận.'),
    node('li', '', 'Nếu thấy Buy an instant reset, đó là lựa chọn trả phí. Xem giá trước khi mua.'),
    node('li', '', 'Nếu không có tùy chọn nào, chờ giờ đặt lại hiển thị trên dashboard.')
  );
  byId('extra').append(paths, node('p', 'reset-tip',
    'Trong Codex Desktop: Settings → Usage & billing. Sau khi thực hiện, quay lại đây và bấm Làm mới.'));
  const usage = node('a', 'primary usage-link', 'Mở trang Usage');
  usage.href = 'https://chatgpt.com/settings/usage';
  usage.target = '_blank';
  usage.rel = 'noopener noreferrer';
  actions.replaceChildren(button('Đóng', () => dialog.close()), usage);
}
function details(a) {
  modal('Chi tiết tài khoản', nameOf(a));
  const dl = node('dl');
  const field = (key, value) => dl.append(node('dt', '', key), node('dd', '', String(value)));
  field('Gói', planOf(a));
  field('ID tài khoản', masked ? 'Đã ẩn' : a.account_id || 'Chưa rõ');
  field('Bản lưu', a.saved ? 'Đã lưu trên máy' : 'Chưa lưu');
  for (const key of Object.keys(labels)) {
    const v = valueOf(a.quota, key);
    if (v === null) continue;
    field(labels[key], 'Đã dùng ' + percent.format(100 - v) + '%');
    const timestamp = a.quota[key + '_reset_at'];
    if (Number.isFinite(timestamp)) {
      const reset = new Date(timestamp * 1000);
      if (Number.isFinite(reset.getTime())) field('Đặt lại', reset.toLocaleString('vi-VN'));
    }
  }
  byId('extra').append(dl);
  actions.replaceChildren(button('Đóng', () => dialog.close()));
  if (a.saved && a.filename) actions.prepend(button('Xóa bản lưu', () => confirmDelete(a), 'danger-text needs-data', 'trash'));
  if (a.is_active) actions.append(button(a.saved ? 'Cập nhật bản lưu' : 'Lưu phiên',
    () => confirmSave(a), 'primary needs-data', 'save'));
  else if (a.filename) actions.append(button('Chuyển', () => confirmSwitch(a), 'primary needs-data', 'switch'));
  lockControls();
}
function addAccount() {
  const current = model.current;
  if (!current && !model.demo) return confirmLogin();
  modal('Thêm tài khoản', model.demo ? 'Bản thử chỉ dùng dữ liệu mẫu. Đăng nhập thật đã tắt.' :
    'Bạn có thể lưu phiên hiện tại trên máy hoặc đăng nhập bằng tài khoản khác.');
  if (current) actions.append(button(current.saved ? 'Cập nhật bản lưu' : 'Lưu phiên hiện tại', () => confirmSave(current), '', 'save'));
  if (!model.demo) actions.append(button('Đăng nhập mới', confirmLogin, 'primary', 'plus'));
}
function confirmLogin() {
  if (model.demo) return;
  modal('Đăng nhập Codex?', 'Lưu công việc và đóng Codex trước khi tiếp tục. Trình duyệt sẽ mở trang đăng nhập. Ứng dụng sẽ lưu phiên hiện tại (nếu có) và phiên mới trên máy, bao gồm thông tin xác thực.');
  actions.append(button('Mở đăng nhập', () => submit('login-new'), 'primary'));
}
function confirmSave(a) {
  modal(a.saved ? 'Cập nhật bản lưu?' : 'Lưu phiên hiện tại?',
    'Thông tin đăng nhập của ' + nameOf(a) + ' sẽ được lưu trên máy.' +
    (a.saved ? ' Bản lưu cũ sẽ được thay thế.' : '') + ' Không chia sẻ thư mục lưu phiên.');
  actions.append(button('Lưu phiên', () => submit('import-current'), 'primary', 'save'));
}
function confirmDelete(a) {
  modal('Xóa bản lưu?', 'Chỉ xóa bản lưu của ' + nameOf(a) +
    ' khỏi máy này. Tài khoản OpenAI và phiên đang dùng không bị xóa. Bạn sẽ cần đăng nhập lại nếu không còn bản lưu khác.');
  actions.append(button('Xóa bản lưu', () => submit('delete', {filename:a.filename}), 'danger', 'trash'));
}
function confirmSwitch(a) {
  modal('Chuyển tài khoản?', 'Chuyển sang ' + nameOf(a) +
    '. Phiên hiện tại sẽ được lưu trên máy trước khi thay đổi. Sau đó, hãy tự mở lại Codex.');
  const label = node('label', 'confirm');
  const input = node('input');
  input.type = 'checkbox';
  label.append(input, model.demo ? 'Tôi hiểu đây là thao tác mô phỏng.' : 'Tôi đã lưu công việc và đóng Codex.');
  byId('extra').append(label);
  const ok = button('Xác nhận chuyển', () => submit('switch', {filename:a.filename, restart_app:false}), 'primary', 'switch');
  ok.disabled = true;
  input.addEventListener('change', () => { ok.disabled = !input.checked; });
  actions.append(ok);
}
function lockControls() {
  byId('refresh').disabled = model.busy;
  byId('refresh').classList.toggle('spinning', model.busy);
  byId('add').disabled = model.busy || model.stale || !model.accounts;
  document.querySelectorAll('.needs-data').forEach(btn => { btn.disabled = model.busy || model.stale; });
  document.querySelectorAll('.details').forEach(btn => { btn.disabled = model.busy; });
}
function busy(waiting) {
  model.busy = waiting;
  byId('active').setAttribute('aria-busy', String(waiting));
  lockControls();
}
function retry(message) {
  notify('alert', message, button('Thử lại', load));
}
async function submit(op, payload = {}) {
  if (model.busy || model.stale) return;
  dialog.close();
  busy(true);
  notify('alert');
  const login = op === 'login-new';
  notify('feedback', login ? 'Hãy hoàn tất đăng nhập trong trình duyệt vừa mở.' : 'Đang xử lý…');
  let ok = false;
  try {
    const res = await fetch('/api/' + op, {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Agent-Manager-Token': csrf },
      body: JSON.stringify(payload), cache: 'no-store', redirect: 'error',
      signal: AbortSignal.timeout(login ? 200000 : 20000)
    });
    const data = await res.json();
    if (!res.ok || !data.ok) {
      notify('feedback');
      const msg = res.status === 403 ? 'Phiên quản lý đã hết hạn. Hãy tải lại trang.' :
        (!masked && data.message) || 'Không thực hiện được. Vui lòng kiểm tra lại phiên đăng nhập.';
      notify('alert', msg, res.status === 403 ? button('Tải lại', () => location.reload()) : null);
      return;
    }
    ok = true;
    const success = {
      'login-new': 'Đã đăng nhập. Hãy mở lại Codex.',
      'import-current': 'Đã lưu phiên hiện tại trên máy.',
      'delete': 'Đã xóa bản lưu khỏi máy.',
      'switch': model.demo ? 'Đã chuyển tài khoản mẫu.' : 'Đã chuyển tài khoản. Hãy mở lại Codex để áp dụng.'
    };
    notify('feedback', success[op]);
  } catch {
    model.stale = true;
    notify('feedback');
    retry('Chưa xác nhận được kết quả. Hãy tải lại danh sách trước khi tiếp tục.');
  } finally { busy(false); }
  if (ok) {
    if (op !== 'delete') clearFilters();
    await load();
  }
}
async function load() {
  if (model.busy) return;
  busy(true);
  const stamp = byId('stamp');
  stamp.textContent = 'Đang kiểm tra…';
  notify('alert');
  try {
    const res = await fetch('/api/accounts', {
      cache: 'no-store', redirect:'error', headers:{'X-Agent-Manager-Token': csrf},
      signal: AbortSignal.timeout(60000)
    });
    if (!res.ok) throw Error();
    const data = await res.json();
    if (!Array.isArray(data.accounts)) throw Error();
    model.accounts = data.accounts;
    model.current = data.accounts.find(a => a.is_active);
    model.demo = Boolean(data.demo);
    model.stale = false;
    model.checked = new Date(data.checked_at || Date.now());
    if (!Number.isFinite(model.checked.getTime())) model.checked = new Date();
    const demo = byId('demo') || node('div', 'demo');
    demo.id = 'demo';
    demo.hidden = !model.demo;
    demo.textContent = 'Dữ liệu mẫu · Thao tác không ảnh hưởng đến tài khoản thật.';
    byId('active').before(demo);
    model.warnings = Array.isArray(data.warnings) ? data.warnings : [];
    showWarnings();
    stamp.textContent = 'Cập nhật lúc ' + clock.format(model.checked);
    stamp.title = model.checked.toLocaleString('vi-VN');
    render();
  } catch {
    model.stale = true;
    stamp.textContent = model.checked ? 'Dữ liệu cũ lúc ' + clock.format(model.checked) : 'Chưa cập nhật';
    if (!model.accounts) byId('active').replaceChildren();
    retry('Không tải được danh sách. Kiểm tra Agent Manager trên máy rồi thử lại.');
  } finally { busy(false); }
}
function showWarnings() {
  const warnings = model.warnings || [];
  notify('warnings', masked && warnings.length ? 'Có cảnh báo về dữ liệu. Hiện email để xem chi tiết.' : warnings.join(' '));
}
byId('privacy').addEventListener('click', () => {
  masked = !masked;
  savePref('masked', masked ? 'yes' : 'no');
  if (masked && !model.stale && !byId('alert').hidden) notify('alert', 'Không thực hiện được. Hãy kiểm tra lại phiên đăng nhập.');
  search.value = '';
  appearance();
  showWarnings();
  render();
});
byId('theme').addEventListener('click', () => {
  dark = !dark;
  savePref('theme', dark ? 'dark' : 'light');
  appearance();
});
byId('refresh').addEventListener('click', load);
byId('add').addEventListener('click', addAccount);
byId('close').addEventListener('click', () => dialog.close());
search.addEventListener('input', renderList);
filter.addEventListener('change', renderList);
sort.addEventListener('change', renderList);
byId('hostname').textContent = location.host;
setInterval(() => document.querySelectorAll('[data-reset]').forEach(resetText), 30000);
appearance();
load();

