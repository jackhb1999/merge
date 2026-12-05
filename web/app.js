(function(){
  var msg=document.getElementById('msg');
  var menu=document.getElementById('ctx');
  var content=document.getElementById('content');
  var ctxTarget=null;
  var acked=false;
  var mode=null;
  var groups={};
  var pending={};
  // The project this page shows. The messages of the IDE go to every window,
  // so the ones of another project are dropped.
  var project=document.body?document.body.getAttribute('data-project'):'';
  function send(o){ if(window.openidea && typeof openidea.postMessage==='function'){ openidea.postMessage(JSON.stringify(o)); } }
  function setHtml(id,html){ var el=document.getElementById(id); if(el && html!==null && html!==undefined){ el.innerHTML=html; } }
  function hideMenu(){ if(menu){ menu.hidden=true; } }
  function selectedLines(hunk){ return Array.from(hunk.querySelectorAll('.dl.selected')).map(function(el){ return Number(el.getAttribute('data-line')); }); }
  function fileInfo(el){ var f=el.closest('[data-file-sec]'); return f?{path:f.getAttribute('data-file-path'),sec:f.getAttribute('data-file-sec')}:{path:null,sec:null}; }
  function handleMenu(id){
    if(id==='select-all'){
      if(ctxTarget){ ctxTarget.closest('.hunk').querySelectorAll('.dl').forEach(function(el){ el.classList.add('selected'); }); }
      return;
    }
    if(id==='word-wrap'){
      document.querySelectorAll('.diff').forEach(function(el){ el.classList.toggle('wrap'); });
      send({t:'act',id:'word-wrap',msg:msg?msg.value:''});
      return;
    }
    var d={t:'act',id:id,msg:msg?msg.value:''};
    if(ctxTarget){
      var info=fileInfo(ctxTarget); d.path=info.path; d.sec=info.sec;
      d.line=Number(ctxTarget.getAttribute('data-line-no')||0);
      d.text=ctxTarget.querySelector('.tx')?ctxTarget.querySelector('.tx').textContent:'';
    }
    send(d);
  }
  document.addEventListener('click',function(e){
    var br=e.target.closest('[data-branches]');
    if(br){ var bm=document.getElementById('branch-menu'); if(bm){ bm.hidden=!bm.hidden; } return; }
    var mi=e.target.closest('[data-menu]');
    if(mi){ handleMenu(mi.getAttribute('data-menu')); hideMenu(); return; }
    var b=e.target.closest('[data-act]');
    if(b){
      var d={t:'act',id:b.getAttribute('data-act'),msg:msg?msg.value:''};
      ['path','sec','value','hunk','line','text'].forEach(function(k){
        var v=b.getAttribute('data-'+k);
        if(v!==null){ d[k]=(k==='hunk'||k==='line')?Number(v):v; }
      });
      if(d.id==='stage-lines'){
        var h=b.closest('.hunk'); d.lines=selectedLines(h);
        if(d.lines.length===0){ return; }
      }
      if(d.id==='copy-hunk'){
        var h=b.closest('.hunk');
        d.id='copy';
        d.text=Array.from(h.querySelectorAll('.dl .tx')).map(function(el){ return el.textContent; }).join('\n');
      }
      send(d); hideMenu(); return;
    }
    var ec=e.target.closest('[data-expand-ctx]');
    if(ec){
      var block=ec.nextElementSibling;
      if(!block){ return; }
      if(!block.innerHTML){
        // The unchanged lines are not sent with the diff: the plugin sends
        // them when the block is opened.
        send({t:'act',id:'expand-ctx',sec:ec.getAttribute('data-sec'),path:ec.getAttribute('data-path'),hunk:Number(ec.getAttribute('data-hunk')),from:Number(ec.getAttribute('data-from')),to:Number(ec.getAttribute('data-to'))});
        return;
      }
      block.hidden=!block.hidden;
      return;
    }
    var row=e.target.closest('[data-select]');
    if(row){ send({t:'select',sec:row.getAttribute('data-sec'),path:row.getAttribute('data-path')}); return; }
    var tab=e.target.closest('[data-tab]');
    if(tab){ send({t:'tab',key:tab.getAttribute('data-tab')}); return; }
    var dl=e.target.closest('.dl');
    if(dl){ dl.classList.toggle('selected'); hideMenu(); return; }
    hideMenu();
  });
  document.addEventListener('contextmenu',function(e){
    var dl=e.target.closest('.dl'); if(!dl) return;
    e.preventDefault(); ctxTarget=dl;
    menu.style.left=Math.min(e.clientX,window.innerWidth-235)+'px';
    menu.style.top=Math.min(e.clientY,window.innerHeight-175)+'px';
    menu.hidden=false;
  });
  document.addEventListener('keydown',function(e){
    if(e.target && e.target.tagName==='TEXTAREA') return;
    if(e.key==='Escape'){ hideMenu(); return; }
    if(!e.ctrlKey) return;
    if(e.key==='Enter'){ if(ctxTarget){ handleMenu('open-in-editor'); e.preventDefault(); } }
    else if(e.key.toLowerCase()==='a'){ if(ctxTarget){ handleMenu('select-all'); e.preventDefault(); } }
    else if(e.key.toLowerCase()==='c'){ if(ctxTarget){ handleMenu('copy'); e.preventDefault(); } }
  });
  if(msg){ msg.addEventListener('input',function(){ send({t:'msg',v:this.value}); }); }
  // The content region is patched, never rebuilt: the page keeps the scroll
  // position, the selection and the focus, so the view does not flash.
  function resetContent(m){
    if(mode===m){ return; }
    mode=m;
    content.innerHTML='';
    groups={};
    pending={};
  }
  function groupOf(sec){
    var g=groups[sec];
    if(g){ return g; }
    var el=document.createElement('section');
    el.className='grp';
    el.setAttribute('data-grp',sec);
    var head=document.createElement('div');
    head.className='grp-head';
    var body=document.createElement('div');
    body.className='grp-body';
    el.appendChild(head);
    el.appendChild(body);
    content.appendChild(el);
    g={el:el,head:head,body:body,files:{}};
    groups[sec]=g;
    return g;
  }
  function fileOf(sec,path){
    var g=groups[sec];
    if(!g){ return null; }
    var el=g.files[path];
    if(el){ return el; }
    el=document.createElement('div');
    el.className='file';
    el.setAttribute('data-file-sec',sec);
    el.setAttribute('data-file-path',path);
    var row=document.createElement('div');
    row.className='row';
    var box=document.createElement('div');
    box.className='inline';
    box.hidden=true;
    el.appendChild(row);
    el.appendChild(box);
    g.body.appendChild(el);
    g.files[path]=el;
    return el;
  }
  function inlineBox(sec,path){
    var g=groups[sec];
    var el=g && g.files[path];
    return el ? el.querySelector('.inline') : null;
  }
  function setRow(el,html){
    if(el._row===html){ return; }
    var old=el.querySelector('.row');
    if(!old){ return; }
    var tmp=document.createElement('div');
    tmp.innerHTML=html;
    var fresh=tmp.firstElementChild;
    if(fresh){ el.replaceChild(fresh,old); }
    el._row=html;
  }
  function applySummary(html){
    resetContent('summary');
    var el=content.querySelector('.summary');
    if(!html){
      // The counts are shown by the group headers and the status line.
      if(el && el.parentNode){ el.parentNode.removeChild(el); }
      return;
    }
    if(!el){
      el=document.createElement('div');
      el.className='summary';
      content.insertBefore(el,content.firstChild);
    }
    if(el._html!==html){ el.innerHTML=html; el._html=html; }
  }
  function applyFiles(sec,head,items,last){
    resetContent('summary');
    // A group with many files comes in several messages.
    var p=pending[sec];
    if(!p){ p={head:head,items:[]}; pending[sec]=p; }
    if(head){ p.head=head; }
    var list=items||[];
    for(var i=0;i<list.length;i++){ p.items.push(list[i]); }
    if(!last){ return; }
    pending[sec]=null;
    var g=groupOf(sec);
    if(g.head && g.head._html!==p.head){ g.head.innerHTML=p.head; g.head._html=p.head; }
    var seen={};
    for(var j=0;j<p.items.length;j++){
      var it=p.items[j];
      seen[it.path]=1;
      var el=fileOf(sec,it.path);
      if(!el){ continue; }
      setRow(el,it.row);
      var box=el.querySelector('.inline');
      if(box && !!it.open===box.hidden){ box.hidden=!it.open; }
    }
    var stale=[];
    for(var key in g.files){ if(!seen[key]){ stale.push(key); } }
    for(var k=0;k<stale.length;k++){
      var old=g.files[stale[k]];
      if(old && old.parentNode){ old.parentNode.removeChild(old); }
      delete g.files[stale[k]];
    }
  }
  function applyTab(key,sec,path,row){
    var g=groups[sec];
    var el=g && g.files[path];
    if(mode!=='tab' || !el){
      resetContent('tab');
      el=document.createElement('div');
      el.className='file';
      el.setAttribute('data-file-sec',sec);
      el.setAttribute('data-file-path',path);
      el.innerHTML=row;
      var box=document.createElement('div');
      box.className='inline';
      el.appendChild(box);
      content.appendChild(el);
      groups[sec]={el:null,head:null,body:content,files:{}};
      groups[sec].files[path]=el;
    } else {
      setRow(el,row);
    }
    setActiveTab(key);
  }
  function applyInline(sec,path,open){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    box.innerHTML='';
    box.hidden=!open;
  }
  function applyChunk(sec,path,html){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    box.insertAdjacentHTML('beforeend',html);
  }
  function applyCtx(sec,path,from,to,html){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    var blocks=box.querySelectorAll('.ctx-lines');
    for(var i=0;i<blocks.length;i++){
      var b=blocks[i];
      if(Number(b.getAttribute('data-from'))===from && Number(b.getAttribute('data-to'))===to){
        b.innerHTML=html;
        b.hidden=false;
        return;
      }
    }
  }
  function setActiveTab(key){
    var tabs=document.querySelectorAll('.tab');
    for(var i=0;i<tabs.length;i++){
      tabs[i].classList.toggle('active', tabs[i].getAttribute('data-tab')===key);
    }
  }
  function applyState(d){
    acked=true;
    setHtml('branch-label',d.branch);
    setHtml('branch-menu',d.branch_menu);
    setHtml('ctx',d.ctx);
    setHtml('tabs',d.tabs);
    setHtml('commit-row',d.commit);
    setHtml('cursor',d.cursor);
    setHtml('msg-status',d.status);
    setHtml('cmdlog',d.cmdlog);
    setHtml('composer-author',d.author);
    if(typeof d.message==='string' && msg && msg.value!==d.message && document.activeElement!==msg){ msg.value=d.message; }
    if(d.tab){ setActiveTab(d.tab); }
  }
  if(window.openidea && typeof openidea.onMessage==='function'){
    openidea.onMessage(function(text){
      var d; try{ d=JSON.parse(text); }catch(err){ return; }
      // The messages of another project are not ours.
      if(typeof d.project==='string' && d.project!==project){ return; }
      if(d.t==='state'){ applyState(d); return; }
      if(d.t==='summary'){ applySummary(d.html); return; }
      if(d.t==='files'){ applyFiles(d.sec,d.head,d.items||[],d.last!==false); return; }
      if(d.t==='tab'){ applyTab(d.key,d.sec,d.path,d.row); return; }
      if(d.t==='inline'){ applyInline(d.sec,d.path,d.open); return; }
      if(d.t==='chunk'){ applyChunk(d.sec,d.path,d.html); return; }
      if(d.t==='ctx'){ applyCtx(d.sec,d.path,Number(d.from),Number(d.to),d.html); return; }
    });
  }
  // The plugin answers with the whole state. The document is the same every
  // time, so the frame is never reloaded and the view never flashes.
  function requestState(){ if(!acked){ send({t:'ready'}); } }
  requestState();
  setTimeout(requestState,250);
  setTimeout(requestState,1000);
})();
