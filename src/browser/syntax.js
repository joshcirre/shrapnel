// A tolerant presentation lexer for snippets and unfinished edits. Keep the
// original strings for copy/download. Rendering only ever creates text nodes.
const shrapnelWords=new Set(('app import module table struct enum signal wire model approval read preview '+
  'pub cli web human agent spark fuse draft fn component page drill proposal '+
  'let if else and or not for in return emit fail needs fails require expect scenario '+
  'workspace action screen expose workflow provide effect await raw '+
  'view section header nav footer row panel stack split notice title heading text code '+
  'label caption image alt button link to form field audience online offline '+
  'badge metric fact evidence tone external browser description icon styles assets sources '+
  'editor replay recovery simulate omit digest download timeline benchmark history shortcut '+
  'step change fork answer replace with restore example compare original alternative prefix '+
  'explain retest prompt task include voxels instrument beats demo rewind sound '+
  'approve reject pending stale clear layer from show var where by desc limit delete tabs tab details '+
  'search print copy save as confirm primary optional decimals unit lines suggest file today now undo redo random say says break continue me final http call gives saves').split(' '));
// A value between braces can have quotes of its own. Dates are one word.
const syntaxParts=/(?:\/\/.*)|raw\s+"(?:[^"\\]|\\.)*"?|"(?:\{(?:[^"{}]|"(?:[^"\\]|\\.)*")*\}|[^"\\]|\\.)*"?|<-|->|==|!=|<=|>=|\+=|-=|[A-Za-z_][A-Za-z_0-9]*|\d{4}-\d\d-\d\d(?:T\d\d:\d\d(?::\d\d)?)?|\d\d:\d\d|\d+|\s+|./gu;
const syntaxNames=/^[a-zA-Z_]/;
// Preserve the public styling hooks used by existing browser programs.
const syntaxHooks={keyword:'keyword',type:'type',string:'string',comment:'comment',literal:'number',arrow:'keyword'};

function syntaxLine(line) {
  // A raw text ends at its own quote. Its braces are nobody's.
  const tokens=(line.match(syntaxParts)??[]).flatMap(part=>/^(raw)(\s+)(".*)$/.exec(part)?.slice(1)??part);
  const nodes=[];
  function add(kind,value) {
    if(!kind){nodes.push(value);return;}
    const span=el('span','tok-'+kind,value);
    if(syntaxHooks[kind])span.classList.add(syntaxHooks[kind]);
    nodes.push(span);
  }
  let prev='',raw=false;
  for(let i=0;i<tokens.length;i++) {
    const word=tokens[i];
    if(/^\s/.test(word)){add('',word);continue;}
    const next=/^\s/.test(tokens[i+1]??'')?tokens[i+2]:tokens[i+1];
    if(word.startsWith('//'))add('comment',word);
    else if(word[0]==='"') {
      // Raw literals contain e.g. JavaScript blocks, not template expressions.
      if(raw)add('string',word);
      else {
        const braces=/\{(?:[^"{}]|"(?:[^"\\]|\\.)*")+\}/g;
        let offset=0;
        for(const match of word.matchAll(braces)) {
          add('string',word.slice(offset,match.index));
          add('interpolation',match[0]);
          offset=match.index+match[0].length;
        }
        add('string',word.slice(offset));
      }
    } else if(word==='<-' || word==='->')add('arrow',word);
    else if(/^(?:==|!=|<=|>=|\+=|-=|[=+*/%<>-])$/.test(word))add('operator',word);
    else if(/^\d/.test(word) || ['true','false','none'].includes(word))add('literal',word);
    else if(syntaxNames.test(word)) {
      if(prev==='.')add(next==='('?'call':'property',word);
      else if(prev==='let' || prev==='var' || next==='<-')add('binding',word);
      else if(shrapnelWords.has(word))add('keyword',word);
      else if(next==='(')add('call',word);
      else if(/^[A-Z]/.test(word))add('type',word);
      else add(next===':'?'field':'',word);
    } else add('punctuation',word);
    raw=word==='raw'&&prev!=='.';
    prev=word;
  }
  return nodes;
}

function highlight(text,badLine=null) {
  return text.replace(/\n$/,'').split('\n').map((line,i)=>{
    const item=el('span',badLine===i+1?'line invalid':'line',...syntaxLine(line));
    item.dataset.line=i+1;
    return item;
  });
}
