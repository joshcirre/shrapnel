// The installer passes a *trusted build* of the player. Only run JSON,
// choice numbers and editable values come from an agent.
import {defineJuniorPlugin, pluginToolOutputSchema, PluginToolInputError, zodTool} from '@sentry/junior-plugin-api';
import {z} from 'zod';
import {RoomError,roomTools,formTypes,entries} from './room.mjs';
import {recoveryTool} from './recovery.mjs';
export {shrapnelCheckPlugin, checkService} from './check-plugin.mjs';
export {shrapnelIncidentPlugin, incidentService} from './incident.mjs';

export function shrapnelRecoveryPlugin(options) {
  const definition=recoveryTool(z,options);
  const inspect=zodTool({
    ...definition,
    outputSchema:pluginToolOutputSchema.extend(definition.outputSchema.shape),
    privateTraceResult:({through,available})=>({through,available})
  });
  return defineJuniorPlugin({
    manifest:{name:'shrapnel-recovery',displayName:'Shrapnel recovery',
      description:'Inspect one saved repair without calling a model or changing files.'},
    hooks:{tools:()=>({inspect})}
  });
}

function loadPlayer(html) {
  function read(id) {
    const head = 'id="' + id + '">';
    const start = html.indexOf(head);
    const end = html.indexOf('</script>',start);
    if (start < 0 || end < 0) throw new Error('Expected a Shrapnel player with ' + id);
    return html.slice(start + head.length, end);
  }
  const module = new WebAssembly.Module(Buffer.from(read('runtime'),'base64'));
  const apps = JSON.parse(read('manifest')).apps;
  const players = new Map();
  for (const {workspace,source,seed} of apps) {
    const runtime = new WebAssembly.Instance(module,{}).exports;
    function call(op, request) {
      const input = Buffer.from(JSON.stringify(request));
      const ptr = runtime.input(input.length);
      if (!ptr) throw new PluginToolInputError('Request too large.', {reason:'request_too_large'});
      new Uint8Array(runtime.memory.buffer,ptr,input.length).set(input);
      const size = runtime.invoke(op);
      const answer = JSON.parse(Buffer.from(runtime.memory.buffer,runtime.output(),size).toString('utf8'));
      if (answer.error) throw new PluginToolInputError(answer.error,{reason:'invalid_decision'});
      return answer;
    }
    call(0,{source,seed});
    // 2 uses the agent channel and the same compact view as play --agent --brief.
    players.set(workspace, request => call(2,request));
  }
  return players;
}

export function fireDrillPlugin({html}) {
  const players = loadPlayer(html);
  const {value,field} = formTypes(z);
  const play = zodTool({
    annotations: {readOnlyHint:true, openWorldHint:false},
    description: 'Practice a simulated incident. Begin with no picks. Continue with runJson and one visible choice number in picks. Supply editable fields by name. Use nonblank strings for Text. ' + entries + ' A metric named in decimals is an amount too. Only use fictional details. Empty choices means the run is complete.',
    inputSchema: z.strictObject({
      exercise: z.enum([...players.keys()]),
      picks: z.array(z.int().positive()).max(128).optional(),
      fields: z.record(z.string(),value).optional(),
      submissions: z.array(z.record(z.string(),value)).max(128).optional(),
      runJson: z.string().max(262144).optional()
    }),
    outputSchema: pluginToolOutputSchema.extend({
      title: z.string(),
      history: z.array(z.string()),
      evidence: z.array(z.string()),
      facts: z.record(z.string(),z.array(z.record(z.string(),z.unknown()))).optional(),
      choices: z.array(z.object({
        number:z.int(),label:z.string(),detail:z.string(),confirm:z.string().optional(),
        fields:z.array(field).optional()
      })),
      metrics: z.record(z.string(),z.int()),
      decimals: z.record(z.string(),z.int()).optional(),
      units: z.record(z.string(),z.string()).optional(),
      origins: z.record(z.string(),z.int()),
      runJson: z.string()
    }),
    privateTraceResult: result => ({decisions:result.history.length, complete:result.choices.length === 0}),
    async execute({exercise,picks = [],fields,submissions,runJson}) {
      let run;
      if (runJson !== undefined) {
        try { run = JSON.parse(runJson); }
        catch { throw new PluginToolInputError('Expected exported run JSON.',{reason:'invalid_run'}); }
        if (!run || typeof run !== 'object' || Array.isArray(run)) {
          throw new PluginToolInputError('Expected a run object.',{reason:'invalid_run'});
        }
      }
      const {run: completed, ...visible} = players.get(exercise)({run,picks,fields,submissions});
      return {...visible,runJson:JSON.stringify(completed)};
    }
  });
  return defineJuniorPlugin({
    manifest:{name:'fire-drill',displayName:'Fire Drill',description:'Practice an offline incident using the same evidence as the human player.'},
    hooks:{tools:() => ({play})}
  });
}

export function shrapnelRoomPlugin(options) {
  const definitions = roomTools(z,options);
  const tools = Object.fromEntries(Object.entries(definitions).map(([name,definition]) => [name,zodTool({
    ...definition,
    outputSchema:pluginToolOutputSchema.extend(definition.outputSchema.shape),
    privateTraceResult: result => {
      if (name === 'observe') return {checkpoint:result.at,choices:result.choices.length,pending:result.reviews.length};
      if (name === 'preview') return {checkpoint:result.at,changes:result.changes.length,previews:result.previews.length};
      return {checkpoint:result.revision,kind:result.event.kind,reused:result.reused};
    },
    async execute(input) {
      try { return await definition.execute(input); }
      catch (error) {
        if (error instanceof RoomError && error.code !== 'unavailable') {
          throw new PluginToolInputError(error.message,{reason:error.code});
        }
        throw error;
      }
    }
  })]));
  return defineJuniorPlugin({
    manifest:{name:'shrapnel-room',displayName:'Shrapnel room',description:'Inspect an incident and propose a change for human review.'},
    hooks:{tools:() => tools}
  });
}
