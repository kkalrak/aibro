const token = location.hash.slice(1);
history.replaceState(null, '', '/');
const screen = document.querySelector('#screen');
const statusLine = document.querySelector('#status');
const buttons = [...document.querySelectorAll('[data-view]')];
const views = new Map();
let active;
let prefs = {tabs:{}, selected:'shell1', width:15};
let saving = Promise.resolve();
function savePreferences() {
  const body = JSON.stringify(prefs);
  saving = saving.then(() => send('preferences', body)).catch(error => status(error.message));
}

async function send(path, body = '') {
  const response = await fetch('/' + path, {method:'POST', headers:{Authorization:'Bearer ' + token}, body});
  if (!response.ok) throw Error(await response.text());
  return response;
}
const commands = [...document.querySelectorAll('[data-command]')];
const startAuto = document.querySelector('#start-auto');
const stopAuto = document.querySelector('#stop-auto');
const dialog = document.querySelector('#prompt-settings');
const promptInput = document.querySelector('#prompt');
document.querySelector('#copy-prompt').onclick = () => {
  promptInput.focus();
  if (promptInput.selectionStart === promptInput.selectionEnd) promptInput.select();
  copySelection();
};
const copyNotice = document.querySelector('#copy-notice');
let copyNoticeTimer;
function copySelection() {
  if (!document.execCommand('copy')) {
    status('클립보드에 복사하지 못했습니다.');
    return;
  }
  clearTimeout(copyNoticeTimer);
  copyNotice.showPopover();
  copyNoticeTimer = setTimeout(() => copyNotice.hidePopover(), 1200);
}
function copyOnDrag(element, hasSelection) {
  element.addEventListener('mousedown', down => {
    if (down.button !== 0) return;
    window.addEventListener('mouseup', up => {
      if (up.button === 0 && (up.clientX !== down.clientX || up.clientY !== down.clientY) && hasSelection()) {
        copySelection();
      }
    }, {once:true, capture:true});
  }, {capture:true});
}
copyOnDrag(promptInput, () => promptInput.selectionStart !== promptInput.selectionEnd);
const delayInput = document.querySelector('#delay');
const autoStatus = document.querySelector('#auto-status');
function remaining(view) {
  return Math.max(0, Math.ceil(view.delay - (performance.now() - view.lastActivity) / 1000));
}
function updateAuto() {
  startAuto.disabled = !active?.running || active.armed;
  stopAuto.disabled = !active?.armed;
  const label = active?.armed ? `${remaining(active)}초` : active?.autoStatus || '';
  if (autoStatus.textContent !== label) autoStatus.textContent = label;
}
function screenText(term) {
  const buffer = term.buffer.active;
  const rows = [];
  for (let i = 0; i < term.rows; i++) rows.push(buffer.getLine(buffer.baseY + i)?.translateToString(true) || '');
  return rows.join('\n');
}
function disarm(view, message = '') {
  view.armed = false;
  view.autoStatus = message;
  if (view === active) updateAuto();
}
function editPrompt() {
  promptInput.value = active.prompt;
  delayInput.value = active.delay;
  dialog.returnValue = '';
  dialog.showModal();
  promptInput.focus();
}
document.querySelector('#settings').onclick = editPrompt;
dialog.onclose = () => {
  if (dialog.returnValue === 'save') {
    const prompt = promptInput.value.trim();
    const seconds = delayInput.valueAsNumber;
    if (prompt && Number.isSafeInteger(seconds) && seconds > 0) {
      active.prompt = prompt;
      active.delay = seconds;
      prefs.tabs[active.kind] = {prompt, delay:seconds};
      savePreferences();
      active.lastActivity = performance.now();
      updateAuto();
    } else status('프롬프트와 1초 이상의 정수를 입력하세요.');
  }
  active.term.focus();
};
startAuto.onclick = () => {
  if (!active.prompt) return editPrompt();
  active.lastScreen = screenText(active.term);
  active.lastActivity = performance.now();
  active.armed = true;
  updateAuto();
  active.term.focus();
};
stopAuto.onclick = () => disarm(active, '정지됨');
function updateCommands() {
  for (const button of commands) button.disabled = !active?.running;
  updateAuto();
}
function status(message) {
  statusLine.textContent = message;
  statusLine.hidden = !message;
}

function createView(kind) {
  const pane = document.createElement('div');
  pane.className = 'terminal-view';
  screen.append(pane);
  const term = new Terminal({
    fontFamily: "'Cascadia Mono', Consolas, monospace",
    fontSize: 14,
    lineHeight: 1.2,
    theme: {background:'#101419'}
  });
  const fit = new FitAddon.FitAddon();
  term.loadAddon(fit);
  term.open(pane);
  copyOnDrag(pane, () => term.hasSelection());
  const view = {kind,pane,term,fit,busy:false,running:false,message:'',queue:Promise.resolve()};
  function enqueue(op,body) {
    view.queue = view.queue.then(() => send(kind + '/' + op,body)).catch(error => report(view,error.message));
  }
  const saved = prefs.tabs[kind];
  view.prompt = typeof saved?.prompt === 'string' ? saved.prompt : '';
  view.delay = Number.isSafeInteger(saved?.delay) && saved.delay > 0 ? saved.delay : 10;
  term.onData(data => {
    view.lastActivity = performance.now();
    if (view.running) enqueue('input',data);
  });
  term.onResize(({cols,rows}) => { if (view.running) enqueue('resize',JSON.stringify([cols,rows])); });
  return view;
}

function report(view,message) {
  view.message = message;
  if (active === view) status(message);
}

async function submitLine(view, line) {
  const path = view.kind + '/input';
  const input = view.term.modes.bracketedPasteMode ? '\x1b[200~' + line + '\x1b[201~' : line;
  await send(path, input);
  // Interactive CLIs can classify an immediate Enter as part of the paste burst.
  await new Promise(done => setTimeout(done, 100));
  await send(path, '\r');
  view.lastActivity = performance.now();
}

async function run(view) {
  if (view.busy) return;
  view.busy = true;
  const {term,kind} = view;
  report(view,'PowerShell 시작 중…');
  try {
    await view.queue;
    await send(kind + '/start',JSON.stringify({cols:term.cols,rows:term.rows}));
    view.running = true;
    updateCommands();
    term.reset();
    if (active === view) view.fit.fit();
    let firstOutput = true;
    for (;;) {
      const response = await send(kind + '/output');
      const data = new Uint8Array(await response.arrayBuffer());
      if (data.length) {
        await new Promise(done => term.write(data,done));
        if (firstOutput) {
          firstOutput = false;
          report(view,'');
          if (active === view) requestAnimationFrame(() => {
            if (active !== view) return;
            view.fit.fit();
            term.refresh(0,term.rows-1);
          });
        }
      }
      if (response.headers.get('X-Exited') === '1') break;
      if (view.armed) {
        const current = screenText(term);
        if (current !== view.lastScreen) {
          view.lastScreen = current;
          view.lastActivity = performance.now();
        } else if (remaining(view) === 0) {
          await view.queue;
          if (view.armed && remaining(view) === 0) {
            const prompt = view.prompt;
            view.queue = view.queue.then(() => submitLine(view, prompt)).catch(error => {
              disarm(view, '전송 실패');
              report(view, error.message);
            });
            await view.queue;
          }
        }
        if (view === active) updateAuto();
      }
      if (!data.length) await new Promise(done => setTimeout(done,active === view ? 70 : 200));
    }
    report(view,'세션이 종료되었습니다. 같은 버튼을 누르면 다시 시작합니다.');
  } catch(error) { report(view,error.message); }
  finally { view.running = view.busy = false; disarm(view); updateCommands(); }
}

function select(kind) {
  if (!views.has(kind)) views.set(kind,createView(kind));
  active = views.get(kind);
  if (prefs.selected !== kind) {
    prefs.selected = kind;
    savePreferences();
  }
  for (const view of views.values()) view.pane.hidden = view !== active;
  for (const button of buttons) button.setAttribute('aria-selected',String(button.dataset.view === kind));
  updateCommands();
  status(active.message);
  active.fit.fit();
  active.term.focus();
  run(active);
}
new ResizeObserver(() => active?.fit.fit()).observe(screen);
const widthButton = document.querySelector('#width');
widthButton.onclick = async () => {
  if (widthButton.disabled) return;
  const next = widthButton.textContent === '15%' ? '30' : '15';
  widthButton.disabled = true;
  try {
    await send('width', next);
    widthButton.textContent = next + '%';
    prefs.width = Number(next);
    savePreferences();
  } catch (error) {
    status(error.message);
  } finally {
    widthButton.disabled = false;
  }
};
// Resolve the CLI directly so the interactive shell wrappers do not add flags twice.
const launchCommands = {
  codex: `& (Get-Command codex -CommandType Application,ExternalScript -ErrorAction Stop | Select-Object -First 1) -c "mcp_servers.aibro={command='aibro-agent.exe',env_vars=['AIBRO_DATA_DIR','AIBRO_FOLLOW_ACTIVE']}"`,
  claude: `& (Get-Command claude -CommandType Application,ExternalScript -ErrorAction Stop | Select-Object -First 1) --mcp-config "$env:AIBRO_MCP_CONFIG"`,
  opencode: `& { $previous = $env:OPENCODE_CONFIG; try { $env:OPENCODE_CONFIG = Join-Path $env:AIBRO_DATA_DIR 'terminal-opencode.json'; opencode } finally { $env:OPENCODE_CONFIG = $previous } }`,
};
const launchYolo = document.querySelector('#launch-yolo');
function agentCommand(name, yolo) {
  const command = launchCommands[name];
  if (!yolo) return command;
  if (name === 'codex') return command + ' --dangerously-bypass-approvals-and-sandbox';
  if (name === 'claude') return command + ' --dangerously-skip-permissions';
  // A child PowerShell scopes OpenCode's permission settings to this launch.
  const setup = `if ((opencode --version) -match '^1\\.') { $env:OPENCODE_PERMISSION = '{"*":"allow"}' } else { $env:OPENCODE_CLI_CONFIG_CONTENT = '{"session":{"permissions":"autoaccept"}}' }`;
  return `& (Get-Process -Id $PID).Path -NoProfile -Command { ${setup}; ${command} }`;
}
for (const button of commands) button.onclick = () => {
  const view = active;
  if (!view?.running) return;
  const line = agentCommand(button.dataset.command, launchYolo.checked);
  launchYolo.checked = false;
  view.lastActivity = performance.now();
  view.queue = view.queue.then(() => submitLine(view, line))
    .catch(error => report(view, error.message));
  view.term.focus();
};
async function restore() {
  widthButton.disabled = true;
  try {
    const saved = await (await send('preferences')).json();
    if (saved?.tabs && typeof saved.tabs === 'object') prefs.tabs = saved.tabs;
    if (buttons.some(button => button.dataset.view === saved?.selected)) prefs.selected = saved.selected;
    if (saved?.width === 30 || saved?.width === 50) {
      await send('width', '30');
      prefs.width = 30;
      widthButton.textContent = '30%';
    }
  } catch (error) { status(error.message); }
  widthButton.disabled = false;
  for (const button of buttons) button.onclick = () => select(button.dataset.view);
  select(prefs.selected);
}
restore();
