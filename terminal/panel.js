const token = location.hash.slice(1);
history.replaceState(null, '', '/');
const screen = document.querySelector('#screen');
const statusLine = document.querySelector('#status');
const buttons = [...document.querySelectorAll('[data-view]')];
const views = new Map();
let active;

async function send(path, body = '') {
  const response = await fetch('/' + path, {method:'POST', headers:{Authorization:'Bearer ' + token}, body});
  if (!response.ok) throw Error(await response.text());
  return response;
}
const commands = [...document.querySelectorAll('[data-command]')];
function updateCommands() {
  for (const button of commands) button.disabled = !active?.running;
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
  const view = {kind,pane,term,fit,busy:false,running:false,message:'',queue:Promise.resolve()};
  function enqueue(op,body) {
    view.queue = view.queue.then(() => send(kind + '/' + op,body)).catch(error => report(view,error.message));
  }
  term.onData(data => { if (view.running) enqueue('input',data); });
  term.onResize(({cols,rows}) => { if (view.running) enqueue('resize',JSON.stringify([cols,rows])); });
  return view;
}

function report(view,message) {
  view.message = message;
  if (active === view) status(message);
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
      if (!data.length) await new Promise(done => setTimeout(done,active === view ? 70 : 200));
    }
    report(view,'세션이 종료되었습니다. 같은 버튼을 누르면 다시 시작합니다.');
  } catch(error) { report(view,error.message); }
  finally { view.running = view.busy = false; updateCommands(); }
}

function select(kind) {
  if (!views.has(kind)) views.set(kind,createView(kind));
  active = views.get(kind);
  for (const view of views.values()) view.pane.hidden = view !== active;
  for (const button of buttons) button.setAttribute('aria-selected',String(button.dataset.view === kind));
  updateCommands();
  status(active.message);
  active.fit.fit();
  active.term.focus();
  run(active);
}
for (const button of buttons) button.onclick = () => select(button.dataset.view);
new ResizeObserver(() => active?.fit.fit()).observe(screen);
document.querySelector('#width').onchange = e => send('width',String(parseInt(e.target.value))).catch(error => status(error.message));
// Resolve the CLI directly so the interactive shell wrappers do not add flags twice.
const launchCommands = {
  codex: `& (Get-Command codex -CommandType Application,ExternalScript -ErrorAction Stop | Select-Object -First 1) -c "mcp_servers.aibro={command='aibro-agent.exe',env_vars=['AIBRO_DATA_DIR','AIBRO_FOLLOW_ACTIVE']}"`,
  claude: `& (Get-Command claude -CommandType Application,ExternalScript -ErrorAction Stop | Select-Object -First 1) --mcp-config "$env:AIBRO_MCP_CONFIG"`,
  opencode: `& { $previous = $env:OPENCODE_CONFIG; try { $env:OPENCODE_CONFIG = Join-Path $env:AIBRO_DATA_DIR 'terminal-opencode.json'; opencode } finally { $env:OPENCODE_CONFIG = $previous } }`,
};
for (const button of commands) button.onclick = () => {
  if (!active?.running) return;
  active.term.paste(launchCommands[button.dataset.command]);
  active.term.focus();
};
select('shell1');
