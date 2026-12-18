const vscode = require('vscode');
const { LanguageClient } = require('vscode-languageclient/node');

let client;

const program = () => vscode.workspace.getConfiguration('murulang').get('path');

async function start() {
  await client?.stop().catch(() => {});
  client = new LanguageClient(
    'murulang',
    'Murulang',
    { command: program(), args: ['lsp'] },
    { documentSelector: [{ language: 'muru' }] },
  );
  try {
    await client.start();
  } catch {
    client = undefined;
    const choice = await vscode.window.showWarningMessage(
      `Murulang couldn't start "${program()}". Highlighting works without it; errors, types and completion don't.`,
      'Open Settings',
    );
    if (choice) vscode.commands.executeCommand('workbench.action.openSettings', 'murulang.path');
  }
}

async function run() {
  const document = vscode.window.activeTextEditor?.document;
  if (document?.languageId !== 'muru') return;
  await document.save();
  const task = new vscode.Task(
    { type: 'process' },
    vscode.TaskScope.Workspace,
    'run',
    'Murulang',
    new vscode.ProcessExecution(program(), ['run', document.fileName]),
  );
  vscode.tasks.executeTask(task);
}

exports.activate = (context) => {
  context.subscriptions.push(
    vscode.commands.registerCommand('murulang.run', run),
    vscode.commands.registerCommand('murulang.restart', start),
    vscode.workspace.onDidChangeConfiguration((e) => e.affectsConfiguration('murulang.path') && start()),
  );
  return start();
};

exports.deactivate = () => client?.stop();
