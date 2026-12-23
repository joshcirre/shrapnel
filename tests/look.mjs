// `frag look` reads what somebody types as the page does.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {bin,root} from './host.mjs';

const read = name => readFileSync(join(root,'src/player',name),'utf8');
const {readAmount,readMoment,readWhole} = new Function('CSS','window',
  read('fields.js') + '\nreturn {readAmount,readMoment,readWhole};')({supports:() => true},{});

// Each form says what it got, and changes nothing.
const kinds = {
  Whole:['Int','',readWhole],
  Amount:['Int',' decimals 2',text => readAmount(text,2)],
  Rate:['Int',' decimals 3',text => readAmount(text,3)],
  Tenths:['Int',' decimals 1',text => readAmount(text,1)],
  Day:['Date','',text => readMoment('Date',text)],
  Hour:['Time','',text => readMoment('Time',text)],
  Moment:['DateTime','',text => readMoment('DateTime',text)]
};
const app = `app Typed

table seen { id: Int }
${Object.entries(kinds).map(([name,[kind]]) => `
pub(web) spark got_${name.toLowerCase()}(value: ${kind}):
    needs seen.write
    require false else "It got {value}."
`).join('')}
page "Typed":
${Object.entries(kinds).map(([name,[,rest]]) => `    form "Save ${name}" -> got_${name.toLowerCase()}:
        field value "${name}"${rest}
`).join('')}`;

const numbers = ['12','0012','１２','－１，２３４','-3','−3','+3','-0','0','1,234','1 234 567','-1,234,567','12\u202f345','9007199254740991','9007199254740993',
  '12,5','12,50','12.5','12.50','1.5','.5',',5','1.234','12.0','0.29','1.15','49,95','1,23,456','1234,567','1234.567','1 23','12 50','1e3','12abc','-','--3','.','12.','12,','€12','0x10','twelve','1.2.3',
  '1,234.50','1.234,50','1.234,5','1.234.567,89','1,234,567.89','90071992547409.91','99999999999999.99','１２．５０','1 234,50','-1\u202f234\u202f567.89','12\u00a0345,6','1\u2009234',
  '12,345,6','12,50.00','12.345','-1.234','0,005','-012,345','1.23,50','1,234,50','1234.567,50','1,2,3','1 234 56','1234 567','1 234.','12.3456','1,2345','0.345','1,234.5','1,5'];
const moments = {
  Day:['2026-07-31','2026-7-1','2028-02-29','2026-02-30','2026-13-01','2026-07','31-07-2026','31/7/2026','26-07-31'],
  Hour:['14:05','9:05','24:00','12:60','12'],
  Moment:['2026-07-31T14:05','2026-07-31 14:05','2026-07-31 9:05','2026-07-31','2026-02-30 10:00']
};

test('what somebody fills in means the same as on the page',t => {
  const dir = mkdtempSync(join(tmpdir(),'frag-typed-'));
  t.after(() => rmSync(dir,{recursive:true,force:true}));
  const file = join(dir,'typed.shr');
  writeFileSync(file,app);
  const look = (...steps) => JSON.parse(spawnSync(bin,['look',file,'--json',...steps],{encoding:'utf8'}).stdout).steps;
  const page = (name,text) => {
    try {
      const value = kinds[name][2](text);
      return value === undefined ? undefined : `It got ${Object.is(value,-0) ? 0 : value}.`;
    } catch (error) {
      return error.message;
    }
  };
  // They are all in one session, one after the other.
  const all = ['Whole','Amount','Rate','Tenths'].flatMap(name => numbers.map(text => [name,text]));
  const steps = look(...all.flatMap(([name,text]) => [`fill ${name}: ${text}`,`press Save ${name}`]));
  assert.equal(steps.length,all.length);
  for (const [i,[name,text]] of all.entries()) {
    const {refused,missing} = steps[i];
    const expected = page(name,text) ?? 'Enter a whole number for “Whole”.';
    assert.equal(refused ?? missing[0].error,expected,`${name} ${text}`);
  }
  for (const [name,texts] of Object.entries(moments)) for (const text of texts) {
    const [{refused,stuck}] = look(`fill ${name}: ${text}`,`press Save ${name}`);
    const expected = page(name,text)?.replace(/T(\d\d:\d\d):00\./,' $1.');
    if (expected?.startsWith('It got')) assert.equal(refused,expected,text);
    // The control of a browser doesn't hold a day that isn't one.
    else assert.ok(stuck.includes(expected ?? 'takes a '),`${text}: ${stuck}`);
  }
});
