// The report pins an immutable prefix across every fork. Build the file
// only after the last page. No credentials or application image in the file.
async function fetchRecording(report, onProgress, active) {
  const {events,digest,fingerprint} = report;
  const format = 'shrapnel.recording/1';
  const steps = [];
  const mismatch = () => new Error('Recording changed. Close this dialog and verify replay again.');
  while (steps.length < events) {
    const page = await api({op:'recording',after:steps.length,through:events,digest});
    if (!active()) return;
    if (page.format !== format || page.digest !== digest || page.events !== events ||
        page.fingerprint !== fingerprint || !page.steps?.length || steps.length + page.steps.length > events) {
      throw mismatch();
    }
    for (const step of page.steps) {
      if (step.seq !== steps.length + 1) throw mismatch();
      steps.push(step);
    }
    onProgress(steps.length);
  }
  if (steps.at(-1)?.digest !== digest) throw mismatch();
  return JSON.stringify({format,fingerprint,events,digest,steps}) + '\n';
}

function saveText(name,contents,type) {
  const link = el('a');
  link.download = name;
  const url = URL.createObjectURL(new Blob([contents], {type}));
  link.href = url;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url),30000);
}

function recordingPanel(report) {
  const note = el('p','caption',
    'Includes participant IDs and submitted values from all rooms. Keep this file private. Restore it with the original app and seed.');
  const messages = el('div','caption');
  messages.setAttribute('role','status');
  const name = 'shrapnel-' + report.digest.slice(0,12) + '.json';
  const save = button('solid', async () => {
    const auth = credential;
    const active = () => dialog.open && save.isConnected && credential === auth;
    save.disabled = true;
    messages.textContent = 'Preparing recording…';
    try {
      const data = await fetchRecording(report, count => {
        messages.textContent = 'Preparing ' + count + ' of ' + report.events + ' events…';
      },active);
      if (!active()) return;
      saveText(name,data,'application/json');
      if (localSession) {
        messages.replaceChildren('Open this recording in a fresh tab of the same app. For the CLI, save both files alongside the recording.',
          el('div','actions',
            button('line',()=>saveText('app.shr',localSession.source,'text/plain'),'Save app.shr'),
            button('line',()=>saveText('app.seed.json',localSession.seed,'application/json'),'Save app.seed.json')),
          el('code','code','shrapnel --app app.shr restore --from ' + name + ' --out replay.sqlite'));
      } else {
        messages.replaceChildren('Run from the original project with this file.',
          el('code','code','shrapnel restore --from ' + name + ' --out replay.sqlite'));
      }
      messages.scrollIntoView({block:'nearest'});
    } catch (error) {
      if (active()) messages.textContent = error.message;
    } finally {
      save.disabled = false;
    }
  },icon('download'),'Download recording');
  return el('div','recording',note,save,messages);
}

async function verify() {
  const auth = credential;
  const result = await api({op:'verify'});
  if (auth !== credential || dialog.open) return;
  const {events,rooms} = result;
  const summary = events + (events === 1 ? ' event' : ' events') + ' replayed across ' +
    rooms + (rooms === 1 ? ' room.' : ' rooms.');
  const proof = el('details','verification',el('summary','','Verification hashes'),
    el('div','proof',el('span','label','Program fingerprint'),el('code','code',result.fingerprint),
      el('span','label','Latest event digest'),el('code','code',result.digest || 'No events yet')));
  modal('Replay verified',el('p','text',summary + (events ? ' Each decision and its effects matched the journal.' : '')),
    proof,
    frame.can_export && events ? recordingPanel(result) : undefined);
}
