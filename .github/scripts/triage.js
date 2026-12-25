// The issue bot (see .github/workflows/triage.yml). On every new device report it:
//   - labels it: good report (the scan's bytes and the real level are given), no data,
//     or old version
//   - closes it if the same hardware was already reported, pointing to that report
//   - keeps the "Most requested devices" issue up to date, so the most wanted devices are clear
// The pure parts are exported for test/triage.test.js; run() is what the workflow calls.

const BOARD_TITLE = 'Most requested devices';
const BOARD_LABEL = 'device-list';
const LABELS = {
  good: { name: 'good report', color: '0e8a16', description: 'Has scan data and the real battery level' },
  noData: { name: 'no data', color: 'cccccc', description: 'The scan caught nothing from the device' },
  old: { name: 'old version', color: 'fbca04', description: 'Sent from an older Battery Hub' },
  duplicate: { name: 'duplicate', color: 'cfd3d7', description: 'This device was already reported' },
  cant: { name: "can't support", color: 'b60205', description: "The device doesn't share its battery level, so it can't be read" },
  works: { name: 'works', color: '0e8a16', description: 'Someone confirmed Battery Hub reads this device' },
  supported: { name: 'supported', color: '1d76db', description: 'Battery Hub reads this device now; waiting for someone to confirm' },
  stale: { name: 'stale', color: 'ededed', description: 'Closed after a week without an answer; a comment from the reporter reopens it' },
  noLead: { name: 'no lead yet', color: 'd4c5f9', description: 'Looked into, but no way to read its battery was found yet; a comment with new information reopens it' },
  fromApp: { name: 'from-app', color: 'c5def5', description: 'Sent from the app by someone without a GitHub account; they answer from the app' },
  board: { name: BOARD_LABEL, color: '5319e7', description: 'The list of requested devices' },
};
const NO_ANSWER = /^_?no response_?$|^(unknown|n\/a|none|-|\?+|no se|不知道)$/i;
// 'don't know' typed any way: dont't, don`t, idk, not sure.
const NO_IDEA = (t) => /^(i?don?t*know|idk|notsure|nose)$/.test(t.toLowerCase().replace(/[^a-z]/g, ''));

const isWorksReport = (issue) => /^\[Works\]/i.test(issue.title || '') || (issue.labels || []).some((l) => (l.name || l) === 'works');
const isDeviceReport = (issue) => /^\[Device\]/i.test(issue.title || '') || (issue.labels || []).some((l) => (l.name || l) === 'device-support');

// The section under a "### Heading" of an issue form.
function section(body, heading) {
  const m = String(body || '').replace(/\r\n/g, '\n').match(new RegExp(`### ${heading}\\s*\\n([\\s\\S]*?)(?=\\n### |$)`, 'i'));
  return m ? m[1].replace(/```[a-z]*\n?/g, '').trim() : '';
}

// Hardware as 'VVVV:PPPP', from 'VID_046D / PID_C54D', 'VID_046D&PID_C54D' or '046d:c54d'.
function hardwareOf(body) {
  const text = String(body || '');
  const m = text.match(/VID_?([0-9A-F]{4})[\s\S]{0,12}?PID_?([0-9A-F]{4})/i) || text.match(/\b([0-9A-F]{4}):([0-9A-F]{4})\b/i);
  // 0000 is what a device with no real id shows; those can't be told apart, so they never match.
  return m && m[1] !== "0000" ? `${m[1]}:${m[2]}`.toUpperCase() : null;
}

function parseReport(issue) {
  const body = issue.body || '';
  const scan = section(body, 'Calibration scan output');
  const actual = section(body, 'Actual battery level during the scan');
  const version = (section(body, 'Battery Hub version').match(/\d+\.\d+\.\d+/) || [])[0] || null;
  const captured = /^Scan \d+: \d+ messages?$/m.test(scan) || /^Feature reports:/m.test(scan) || /report \d+, seen \d+x/.test(scan);
  // The bytes a battery is decoded from. Before 2.0.5 reports often held only message counts.
  const bytes = /report \d+, seen \d+x: [0-9a-fx]{2,}/i.test(scan);
  return {
    hardware: hardwareOf(section(body, 'Vendor / Product ID') || body),
    name: section(body, 'Device').split('\n')[0].trim() || String(issue.title || '').replace(/^\[Device\]\s*/i, ''),
    version,
    captured,
    bytes,
    hasLevel: !!actual && !NO_ANSWER.test(actual.trim()) && !NO_IDEA(actual),
  };
}

function isOlder(version, latest) {
  if (!version || !latest) return false;
  const a = version.split('.').map(Number);
  const b = latest.replace(/^v/, '').split('.').map(Number);
  for (let i = 0; i < 3; i++) if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) < (b[i] || 0);
  return false;
}

// Ids that different makers' products share, so Battery Hub itself goes by the name too (the entries with `product` in
// src/main/hid/drivers/table.js; test/triage.test.js keeps this list equal). Another name there is another device:
// a Fantech headset was closed as a MCHOSE one (#627).
const SHARED_IDS = new Set(['05AC:024F', '0C45:8032', '10D6:B011', '258A:0138', '291D:385D', '342D:E411', '3554:FA0A', '38A6:0001', '38A6:001F']);
const sameDevice = (a, b) => a.hardware === b.hardware
  && (!SHARED_IDS.has(a.hardware) || cleanName(a.name).toLowerCase() === cleanName(b.name).toLowerCase());

// What to do with one new report, given the other device reports. Returns labels to add, an
// optional comment and whether to close it.
function decide(report, others, latest) {
  const labels = [];
  // The report to send people to: an open one, else the oldest that isn't itself a closed copy.
  const same = report.hardware ? others.filter((o) => sameDevice(o, report)).sort((a, b) => a.number - b.number) : [];
  const first = same.find((o) => o.state === 'open' && !o.duplicate) || same.find((o) => !o.duplicate) || same[0];
  const cant = same.find((o) => o.cantSupport);
  if (cant) {
    return { labels: [LABELS.duplicate.name, LABELS.cant.name], close: true, comment: `Thanks! This device (${report.hardware}) was already looked at in #${cant.number}: it doesn't share its battery level, so Battery Hub can't read it. Sorry!` };
  }
  const noLead = same.find((o) => o.noLead);
  if (noLead) {
    return { labels: [LABELS.duplicate.name], close: true, comment: `Thanks! This device (${report.hardware}) was already looked into in #${noLead.number}, and we haven't found a way to read its battery yet. If you have anything new, please comment there: it reopens it.` };
  }
  const supported = same.find((o) => o.supported);
  if (supported) {
    return { labels: [LABELS.duplicate.name], close: true, comment: `Thanks! Battery Hub already reads this device (${report.hardware}): see #${supported.number}. Please update to the latest version (Settings → Check for updates) and add it from Add device. If it still doesn't read, tell us in #${supported.number} what its card says.` };
  }
  if (first) {
    const answered = first.state === 'open'
      ? `Let's continue in #${first.number}: please add a 👍 there, and anything new as a comment.`
      : `#${first.number} has the answer for it.`;
    return { labels: [LABELS.duplicate.name], close: true, comment: `Thanks! This device (${report.hardware}) was already reported, so I'm closing this copy. ${answered}` };
  }
  if (isOlder(report.version, latest)) {
    labels.push(LABELS.old.name, 'needs info');
    return { labels, close: false, comment: `Thanks! This was sent from Battery Hub ${report.version}, and the latest is ${latest.replace(/^v/, '')}. Please update (Settings → Check for updates), run the scan again and post the new result here: it may already be fixed.` };
  }
  if (report.bytes && report.hasLevel) labels.push(LABELS.good.name);
  else if (!report.captured) {
    labels.push(LABELS.noData.name, 'needs info');
    return { labels, close: false, comment: "Thanks! The scan didn't catch anything from this device yet. Please make sure it's on and awake, turn it off and on while the scan runs, and post the new result." };
  }
  return { labels, close: false, comment: null };
}

// The "Most requested devices" issue. Requests count each person who asked and each 👍, and each
// device links only to its main report: closed copies just send people there. The most requested
// devices come first; the rest, the ones Battery Hub already reads, the ones people confirmed and
// the ones that can't be read are folded away below.

// A short, readable device name: no "(Standard system devices)" in any language, no company
// suffixes, no maker said twice ("MCHOSE MCHOSE K99"), and nothing longer than a table cell.
function cleanName(name) {
  let n = String(name || '').replace(/_+/g, ' ').replace(/[\u0000-\u001f\u0300-\u036f]/g, '')
    // A word of Latin letters run into Cyrillic or CJK is a garbled USB string: keep the Latin part.
    .replace(/\b([A-Za-z0-9]+)[\u0400-\u04ff\u3400-\u9fff]\S*/g, '$1')
    .replace(/\([^)]*(system|systém|sistem|систем|系统|系統)[^)]*\)/gi, ' ')
    .replace(/\b(Technology|Electronics|Semiconductor|Corporation|Corp\.?|Co\.,?|Ltd\.?|Inc\.?|INT'L|Computer|Semi\.)(?=\s|,|$)/gi, ' ')
    .replace(/^HP,\s*/i, '')
    .replace(/\s*,\s*(?=\s|$)/g, ' ')
    .replace(/\|/g, '/')
    .replace(/\s+/g, ' ').trim();
  n = n.replace(/^(\S+)\s+(?=\1\b)/i, '');           // "Razer Razer Viper" -> "Razer Viper"
  if (n.length > 45) n = n.split(/(?<=\S{3}),\s|\.\s|\s\(/)[0];  // "Fuxi-H6 (headset), dongle ..." -> "Fuxi-H6"
  if (n.length > 45) n = `${n.slice(0, 44).trim()}…`;
  return n || 'Unknown device';
}

function boardBody(reports, works = []) {
  const rows = new Map();
  for (const r of reports) {
    if (!r.hardware) continue;
    const row = rows.get(r.hardware) || { hardware: r.hardware, reports: [], people: new Set(), votes: 0, good: false };
    row.reports.push(r);
    if (r.author) row.people.add(r.author);
    row.votes += r.votes || 0;
    row.good = row.good || r.good;
    row.works = row.works || r.works;
    row.supported = row.supported || r.supported;
    rows.set(r.hardware, row);
  }
  for (const row of rows.values()) {
    const sorted = row.reports.sort((x, y) => x.number - y.number);
    row.main = sorted.find((r) => r.state === 'open' && !r.duplicate) || sorted.find((r) => r.state === 'open')
      || sorted.find((r) => !r.duplicate) || sorted[0];
    // A device marked can't support leaves the ranking even while its report stays open.
    row.cant = sorted.some((r) => r.cantSupport);
    row.open = sorted.some((r) => r.state === 'open' || r.stale) && !row.cant;
  }
  const score = (r) => r.people.size + r.votes;
  const byScore = (x, y) => score(y) - score(x) || x.main.number - y.main.number;
  const newestFirst = (x, y) => y.main.number - x.main.number;
  const line = (r) => `| ${score(r)} | ${cleanName(r.main.name)} | \`${r.hardware}\` | #${r.main.number} |${r.good ? ' ✅' : ''} |`;
  const head = ['| Asked | Device | ID | Report | Scan |', '|---:|---|---|---|:---:|'];
  const all = [...rows.values()].filter((r) => !r.works);
  const supported = all.filter((r) => r.supported && !r.cant).sort(byScore);
  const waiting = all.filter((r) => r.open && !r.supported);
  const top = waiting.filter((r) => score(r) >= 2).sort(byScore);
  const once = waiting.filter((r) => score(r) < 2).sort(newestFirst);
  const closed = all.filter((r) => !r.open && !r.supported).sort(byScore);

  // Works with: one row per hardware a person confirmed, with how many people did.
  const confirmed = new Map();
  for (const w of [...works].sort((x, y) => x.number - y.number)) {
    if (!w.hardware) continue;
    const row = confirmed.get(w.hardware) || { hardware: w.hardware, name: w.name, number: w.number, people: new Set() };
    row.people.add(w.author || w.number);
    confirmed.set(w.hardware, row);
  }
  const worksRows = [...confirmed.values()].sort((x, y) => y.people.size - x.people.size || x.number - y.number)
    .map((r) => `| ${r.people.size} | ${cleanName(r.name)} | \`${r.hardware}\` | #${r.number} |`);

  const folded = (summary, header, lines) => (lines.length ? [
    `<details><summary>${summary} (${lines.length})</summary>`, '', ...header, ...lines, '', '</details>', '',
  ] : []);
  return [
    'Devices people asked Battery Hub to read. A bot keeps this list up to date.',
    '',
    '**Have one of these?** Add a 👍 to its report instead of opening a new one: the most asked-for devices are looked at first. **Asked** counts each person and each 👍. ✅ means the report has a scan and the real battery level, which is what a fix is built from.',
    '',
    '### Most requested',
    '',
    ...(top.length ? [...head, ...top.map(line)] : ['Nothing yet.']),
    '',
    ...folded('Asked once, newest first', head, once.map(line)),
    ...folded('Supported now: update Battery Hub and tell us if yours works', head, supported.map(line)),
    ...folded('Works: people confirmed Battery Hub reads these', ['| People | Device | ID | Report |', '|---:|---|---|---|'], worksRows),
    ...folded("Can't be read: closed, or the device doesn't share its battery level", head, closed.map(line)),
  ].join('\n').trimEnd();
}

async function allIssues(github, owner, repo) {
  const issues = await github.paginate(github.rest.issues.listForRepo, { owner, repo, state: 'all', per_page: 100 });
  return issues.filter((i) => !i.pull_request);
}
const allDeviceIssues = async (...a) => (await allIssues(...a)).filter(isDeviceReport);
// "It works" reports a person sent, except ones closed as not planned (a mistake or a fake).
const allWorks = async (...a) => (await allIssues(...a))
  .filter((i) => isWorksReport(i) && i.state_reason !== 'not_planned')
  .map((i) => ({ ...parseReport(i), number: i.number, author: i.user && i.user.login }));

async function ensureLabels(github, owner, repo) {
  for (const l of Object.values(LABELS)) {
    await github.rest.issues.createLabel({ owner, repo, ...l }).catch(() => {}); // already there
  }
}

async function updateBoard(github, owner, repo, issues) {
  const reports = issues.map((i) => ({
    ...parseReport(i),
    number: i.number,
    state: i.state,
    author: i.user && i.user.login,
    votes: (i.reactions && i.reactions['+1']) || 0,
    good: (i.labels || []).some((l) => l.name === LABELS.good.name),
    duplicate: (i.labels || []).some((l) => l.name === LABELS.duplicate.name) || i.state_reason === 'duplicate',
    cantSupport: (i.labels || []).some((l) => l.name === LABELS.cant.name),
    works: (i.labels || []).some((l) => l.name === LABELS.works.name),
    stale: (i.labels || []).some((l) => l.name === LABELS.stale.name),
    supported: (i.labels || []).some((l) => l.name === LABELS.supported.name),
  }));
  const body = boardBody(reports, await allWorks(github, owner, repo));
  const boards = await github.paginate(github.rest.issues.listForRepo, { owner, repo, labels: BOARD_LABEL, state: 'all', per_page: 100 });
  const board = boards.find((i) => i.title === BOARD_TITLE);
  if (board) {
    if (board.body !== body) await github.rest.issues.update({ owner, repo, issue_number: board.number, body, state: 'open' });
  } else {
    await github.rest.issues.create({ owner, repo, title: BOARD_TITLE, body, labels: [BOARD_LABEL] });
  }
}

// ---- Keeping the open list to real work ----
// A question the reporter doesn't answer for a week closes the issue (as "stale"), with a note that a
// comment reopens it. A closed issue the reporter (not the maintainer or a bot) comments on reopens.
const STALE_DAYS = 7;
const WAITING = ['needs info', 'no data', 'old version'];
const KEEP = ['supported', 'works', BOARD_LABEL, "can't support", 'no lead yet'];
const isTeam = (c) => !c || (c.user && c.user.type === 'Bot') || ['OWNER', 'MEMBER', 'COLLABORATOR'].includes(c.author_association);
const STALE_NOTE = "Closing this for now, since we haven't heard back in a week. It still counts on the device list in #78. Just comment here when you have the answer and it will be reopened.";

// Whether an issue should close as stale: waiting for the reporter, and the last word was ours, a week ago.
function isStale(issue, lastComment, now = Date.now()) {
  const names = (issue.labels || []).map((l) => l.name || l);
  if (issue.state !== 'open' || issue.pull_request) return false;
  if (!names.some((n) => WAITING.includes(n)) || names.some((n) => KEEP.includes(n))) return false;
  if (lastComment && !isTeam(lastComment)) return false; // the reporter spoke last: it's our turn
  const since = Date.parse((lastComment && lastComment.created_at) || issue.created_at);
  return now - since >= STALE_DAYS * 86400000;
}

// Whether a new comment should reopen a closed issue: closed by us as stale or done, and the comment
// isn't from the team or a bot. "Close with comment" posts the comment a moment before it closes the
// issue, so a comment within a minute of the closing came with it: the person meant to close it (#375).
function shouldReopen(issue, comment) {
  if (!issue || issue.pull_request || issue.state !== 'closed' || isTeam(comment)) return false;
  const closedAt = Date.parse(issue.closed_at), saidAt = Date.parse(comment.created_at);
  if (closedAt && saidAt && Math.abs(closedAt - saidAt) <= 60000) return false;
  const names = (issue.labels || []).map((l) => l.name || l);
  return names.includes('stale') || names.includes('supported') || names.includes('no lead yet') || issue.state_reason === 'completed';
}

async function closeStale(github, owner, repo) {
  const open = await github.paginate(github.rest.issues.listForRepo, { owner, repo, state: 'open', per_page: 100 });
  for (const issue of open) {
    const names = (issue.labels || []).map((l) => l.name);
    if (!names.some((n) => WAITING.includes(n)) || names.some((n) => KEEP.includes(n))) continue;
    const comments = await github.paginate(github.rest.issues.listComments, { owner, repo, issue_number: issue.number, per_page: 100 });
    if (!isStale(issue, comments[comments.length - 1])) continue;
    const n = { owner, repo, issue_number: issue.number };
    await github.rest.issues.createComment({ ...n, body: STALE_NOTE });
    await github.rest.issues.addLabels({ ...n, labels: [LABELS.stale.name] });
    await github.rest.issues.update({ ...n, state: 'closed', state_reason: 'not_planned' });
  }
}

// ---- Comments that try to make people run malware ----
// Bots post a "fix" on fresh issues: a PowerShell line that downloads a program and runs it (#418: one
// fetched from syscache.sbs and dropped a trojan). A comment from outside the team that fetches something
// from the internet and runs it, or runs an encoded PowerShell command, is hidden as spam at once, with a
// warning under it. Hiding can be undone on GitHub if it ever catches an honest comment.
const FETCH = /\b(irm|iwr|invoke-restmethod|invoke-webrequest|curl(\.exe)?|wget|downloadstring|downloadfile|start-bitstransfer|bitsadmin|certutil)\b[^\n]{0,300}?(https?:\/\/|\b[a-z0-9-]+\.[a-z]{2,}\/)/i;
const RUN = /(\biex\b|\binvoke-expression\b|\bstart-process\b|\|\s*(sh|bash|cmd)\b|-urlcache|&\s*\(|\.(exe|ps1|bat|cmd|scr|msi)\b)/i;
const ENCODED = /\bpowershell(\.exe)?\b[^\n]{0,120}\s-(e|ec|enc|encodedcommand)\s+[a-z0-9+\/=]{20,}/i;
const MSHTA = /\bmshta(\.exe)?\s+["']?https?:/i;
// PowerShell that downloads and runs at once with the address hidden, so no URL shows, such as
// iex (irm ("wi{0}sys.s{1}s" -f "n","b")) on issue #438: a download command and Invoke-Expression together.
const PS_DOWNLOAD = /\b(irm|iwr|invoke-restmethod|invoke-webrequest|downloadstring|downloadfile|net\.webclient|start-bitstransfer)\b/i;
const PS_RUN = /\b(iex|invoke-expression)\b/i;
function isMalwareComment(body) {
  const text = String(body || '');
  return (FETCH.test(text) && RUN.test(text)) || (PS_DOWNLOAD.test(text) && PS_RUN.test(text)) || ENCODED.test(text) || MSHTA.test(text);
}
const MALWARE_NOTE = "⚠️ A comment here was hidden: it asked you to run a command that downloads a program from the internet. That is malware, not a fix. Battery Hub never asks you to run commands. If you ran it, disconnect from the internet and run a full antivirus scan.";

async function hideMalware(github, owner, repo, issue, comment) {
  await github.graphql('mutation($id: ID!) { minimizeComment(input: { subjectId: $id, classifier: SPAM }) { minimizedComment { isMinimized } } }', { id: comment.node_id });
  await github.rest.issues.createComment({ owner, repo, issue_number: issue.number, body: MALWARE_NOTE });
}

async function run({ github, context }) {
  const { owner, repo } = context.repo;
  await ensureLabels(github, owner, repo);
  const issues = await allDeviceIssues(github, owner, repo);
  const issue = context.payload.issue;

  if (context.eventName === 'issue_comment') {
    const comment = context.payload.comment;
    if (comment && !isTeam(comment) && isMalwareComment(comment.body)) {
      await hideMalware(github, owner, repo, issue, comment);
      return;
    }
    if (context.payload.action !== 'created') return;
    if (shouldReopen(issue, comment)) {
      const n = { owner, repo, issue_number: issue.number };
      await github.rest.issues.update({ ...n, state: 'open' });
      await github.rest.issues.removeLabel({ ...n, name: LABELS.stale.name }).catch(() => {});
    }
    return;
  }
  if (context.eventName === 'schedule' || context.eventName === 'workflow_dispatch') await closeStale(github, owner, repo);

  if (context.eventName === 'issues' && context.payload.action === 'opened' && issue && isWorksReport(issue)) {
    await github.rest.issues.addLabels({ owner, repo, issue_number: issue.number, labels: [LABELS.works.name] });
  }
  if (context.eventName === 'issues' && context.payload.action === 'opened' && issue && isDeviceReport(issue)) {
    const latest = await github.rest.repos.getLatestRelease({ owner, repo }).then((r) => r.data.tag_name, () => null);
    const others = issues.filter((i) => i.number < issue.number).map((i) => ({
      ...parseReport(i), number: i.number, state: i.state,
      duplicate: (i.labels || []).some((l) => l.name === LABELS.duplicate.name) || i.state_reason === 'duplicate',
      cantSupport: (i.labels || []).some((l) => l.name === LABELS.cant.name),
      supported: (i.labels || []).some((l) => l.name === LABELS.supported.name),
      noLead: (i.labels || []).some((l) => l.name === LABELS.noLead.name),
    }));
    const action = decide(parseReport(issue), others, latest);
    const n = { owner, repo, issue_number: issue.number };
    if (action.labels.length) await github.rest.issues.addLabels({ ...n, labels: action.labels });
    if (action.comment) await github.rest.issues.createComment({ ...n, body: action.comment });
    if (action.close) await github.rest.issues.update({ ...n, state: 'closed', state_reason: 'not_planned' });
    const fresh = await allDeviceIssues(github, owner, repo);
    await updateBoard(github, owner, repo, fresh);
    return;
  }
  await updateBoard(github, owner, repo, issues);
}

module.exports = { SHARED_IDS, run, isStale, shouldReopen, isMalwareComment, parseReport, hardwareOf, decide, boardBody, cleanName, isOlder, isDeviceReport, isWorksReport };
