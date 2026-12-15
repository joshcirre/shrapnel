#!/usr/bin/env node
import {McpServer} from '@modelcontextprotocol/server';
import {StdioServerTransport} from '@modelcontextprotocol/server/stdio';
import {z} from 'zod';
import {roomTools,RoomError} from '../junior/room.mjs';

const server = new McpServer({name:'shrapnel',version:'0.1.0'});
const tools = roomTools(z,{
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
