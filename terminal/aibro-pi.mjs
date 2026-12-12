export default function registerAibro(pi) {
  const { AIBRO_AGENT_EXE, AIBRO_DATA_DIR } = process.env;
  if (!AIBRO_AGENT_EXE || !AIBRO_DATA_DIR) throw new Error('Missing Aibro window settings');
  pi.registerMcpServer('aibro_window', {
    command: AIBRO_AGENT_EXE,
    args: ['--data-dir', AIBRO_DATA_DIR],
    env: { AIBRO_FOLLOW_ACTIVE: '1' },
    exposure: 'direct',
    description: 'Use this browser for the current Aibro window. Start with op tabs.'
  });
}
