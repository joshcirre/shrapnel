#!/usr/bin/env node
import {McpServer} from '@modelcontextprotocol/server';
import {StdioServerTransport} from '@modelcontextprotocol/server/stdio';
import {z} from 'zod';
import {roomTools,RoomError} from '../junior/room.mjs';
import {recoveryTool} from '../junior/recovery.mjs';
import {readFileSync} from 'node:fs';

const server = new McpServer({name:'shrapnel',version:'0.1.0-alpha.3'});
function recovery() {
  const [flag,path,digest]=process.argv.slice(2);
  if(flag!=='--recover'||!path||!digest||process.argv.length!==5) {
    throw new Error('Usage: --recover CHECKPOINT EXPECTED_SHA256');
  }
  const wasm=process.env.SHR_PLAYBACK_WASM || new URL('../../target/site-runtime/wasm32-unknown-unknown/web/shrapnel.wasm',import.meta.url);
  return {inspect:recoveryTool(z,{wasm:readFileSync(wasm),checkpoint:readFileSync(path),digest})};
}

const tools = process.argv.includes('--recover') ? recovery() : roomTools(z,{
  url:process.env.SHRAPNEL_URL || 'http://127.0.0.1:7316',
  room:process.env.SHRAPNEL_ROOM || 'main',
  key:process.env.SHRAPNEL_AGENT_KEY,
  demo:process.argv.includes('--demo')
});
for (const [name,{execute,...spec}] of Object.entries(tools)) {
  server.registerTool('shrapnel_' + name,spec,async input => {
    try {
      const value = await execute(input);
      return {structuredContent:value,content:[{type:'text',text:JSON.stringify(value)}]};
    } catch (error) {
      const problem = error instanceof RoomError
        ? {code:error.code,error:error.message,revision:error.revision,field:error.field}
        : {code:'invalid_reply',error:'Unexpected response from Shrapnel.'};
      return {isError:true,content:[{type:'text',text:JSON.stringify(problem)}]};
    }
  });
}
await server.connect(new StdioServerTransport());
