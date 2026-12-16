// No GitHub addresses, tokens, shell commands, file contents or log text
// come from a model. The installer authorizes exactly one check per call.
function valid(condition) {
  if (!condition) throw new Error('Unexpected GitHub check metadata.');
}

function integer(n, minimum = 1) {
  valid(Number.isSafeInteger(n) && n >= minimum);
  return n;
}

function label(text, limit) {
  valid(
    typeof text === 'string' &&
      text.length > 0 &&
      text.length <= limit &&
      !/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(text)
  );
  return text;
}

export function checkTarget({ repository, revision, run }) {
  valid(
    typeof repository === 'string' &&
      /^[a-z\d][a-z\d-]{0,38}\/(?!\.{1,2}$)[a-z\d._-]{1,100}$/i.test(repository)
  );
  valid(typeof revision === 'string' && /^[a-f0-9]{40}$/.test(revision));
  return { repository, revision, run: integer(run) };
}

export function sameTarget(a, b) {
  return a.repository === b.repository && a.revision === b.revision && a.run === b.run;
}

function checkMetadata(target, raw) {
  valid(raw.id === target.run && raw.head_sha === target.revision);
  return {
    run: target.run,
    revision: target.revision,
    name: label(raw.name, 240),
    status: label(raw.status, 32),
    conclusion: label(raw.conclusion ?? 'pending', 32),
    app: integer(raw.app?.id),
    suite: integer(raw.check_suite?.id),
    annotations: integer(raw.output?.annotations_count, 0),
    finished: label(raw.completed_at ?? 'pending', 64),
  };
}

function location(point) {
  const path = label(point.path, 512);
  valid(!path.startsWith('/') && !path.includes('\\') && !path.split('/').includes('..'));
  return { path, line: integer(point.start_line) };
}

// get(path) performs an authenticated GET on api.github.com for this scope.
// Paths are derived here. Never follow links from a response or a checkpoint.
export async function readGitHub(get, authorized, wait) {
  const target = checkTarget(authorized);
  valid(wait.provider === 'read' && sameTarget(wait.args.target, target));
  const base = '/repos/' + target.repository;
  const checkPath = base + '/check-runs/' + target.run;
  if (wait.binding === 'github.check/v1' && wait.effect === 'GitHub.check') {
    return checkMetadata(target, await get(checkPath));
  }
  valid(wait.binding === 'github.evidence/v1' && wait.effect === 'GitHub.evidence');
  const { check } = wait.args;
  valid(check.run === target.run && check.revision === target.revision);
  const query = new URLSearchParams({
    filter: 'all',
    per_page: '100',
    check_name: label(check.name, 240),
  });
  const page = await get(base + '/commits/' + target.revision + '/check-runs?' + query);
  valid(
    Array.isArray(page.check_runs) &&
      page.check_runs.length <= 100 &&
      integer(page.total_count, 0) >= page.check_runs.length
  );
  const limited = page.total_count > page.check_runs.length;
  const attempts = [];
  const seen = new Set();
  for (const item of page.check_runs) {
    valid(item.head_sha === target.revision && !seen.has(integer(item.id)));
    seen.add(item.id);
    if (item.id === target.run) {
      const current = checkMetadata(target, item);
      valid(Object.keys(current).every((key) => current[key] === check[key]));
    } else if (
      item.app?.id === check.app &&
      item.check_suite?.id === check.suite &&
      item.name === check.name &&
      item.status === 'completed'
    ) {
      attempts.push({ run: item.id, conclusion: label(item.conclusion, 32) });
    }
  }
  valid(seen.has(target.run) || limited);
  const annotations = check.annotations === 0 ? [] : await get(checkPath + '/annotations?per_page=100');
  valid(Array.isArray(annotations) && annotations.length === Math.min(check.annotations, 100));
  // Runners often attach a generic exit-code annotation to ".github".
  // Keep only concrete file locations, never messages, titles or raw_details.
  const locations = annotations
    .filter((item) => item.annotation_level === 'failure' && item.path !== '.github')
    .map(location);
  return {
    run: target.run,
    revision: target.revision,
    locations,
    attempts,
    limited: limited || check.annotations > annotations.length,
  };
}
