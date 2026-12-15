// Explicit, checksum-pinned installation for the local demo. A normal ask,
// replay, page build or test never downloads model weights.
import {createHash} from 'node:crypto';
import {createReadStream} from 'node:fs';
import {link, mkdir, mkdtemp, rm, stat} from 'node:fs/promises';
import {basename, dirname, join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {defaultModel} from './local-model.mjs';

const revision = 'a06e946bb6b655725eafa393f4a9745d460374c9';
const url = 'https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/'+revision+'/'+basename(defaultModel);
const digest = '3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597';

async function verify(path) {
  const sha = createHash('sha256');
  for await (const bytes of createReadStream(path)) sha.update(bytes);
  if (sha.digest('hex')!==digest) throw new Error('Wrong SHA-256 for '+path+'. No existing model was replaced.');
}

export async function install() {
  const directory = dirname(defaultModel);
  await mkdir(directory,{recursive:true});
  const exists = await stat(defaultModel).catch(error=>{
    if (error.code!=='ENOENT') throw error;
    return null;
  });
  if (exists) {
    await verify(defaultModel);
  } else {
    const temporary = await mkdtemp(join(directory,'download-'));
    const path = join(temporary,'weights.gguf');
    try {
      console.log('Fetching '+basename(defaultModel)+' (2.50 GB) from Hugging Face.');
      execFileSync('curl',['-q','--fail','--location','--retry','2','--max-time','1800',
        '--proto','=https','--output',path,url],{stdio:'inherit'});
      await verify(path);
      await link(path,defaultModel);
    } finally {
      await rm(temporary,{force:true,recursive:true});
    }
  }
  console.log('Verified '+defaultModel);
}
