(function(){
  var msg=document.getElementById('msg');
  var menu=document.getElementById('ctx');
  var branchMenu=document.getElementById('branch-menu');
  var repoMenu=document.getElementById('repo-menu');
  var shownRepo='';
  var shownBranch='';
  var content=document.getElementById('content');
  var ctxTarget=null;
  var acked=false;
  var mode=null;
  var groups={};
  var pending={};
  var loading=document.getElementById('loading');
  var waiting={};
  var requestNo=0;
  // Only the rows near the viewport stay in the DOM. The rest are replaced
  // by equal-height holes, so a long diff does not create thousands of nodes.
  var ROW_HEIGHT=18;
  var WINDOW_PAD=600;
  var raf=window.requestAnimationFrame||function(fn){ return setTimeout(fn,16); };
  var windowQueued=false;
  // Actions that only change the page: the plugin answers them at once.
  var VIEW_ACTIONS={expand:1,'toggle-all':1,'word-wrap':1,copy:1,'open-in-editor':1,branches:1,'expand-ctx':1};
  // The project this page shows. The messages of the IDE go to every window,
  // so the ones of another project are dropped.
  var project=document.body?document.body.getAttribute('data-project'):'';
  function send(o){ if(window.openidea && typeof openidea.postMessage==='function'){ openidea.postMessage(JSON.stringify(o)); } }
  function endLoading(request){
    var timer=waiting[request];
    if(timer){ clearTimeout(timer); delete waiting[request]; }
    if(loading && !Object.keys(waiting).length){ loading.hidden=true; }
  }
  function sendAction(d){
    if(!VIEW_ACTIONS[d.id]){
      var request='r'+(++requestNo);
      d.request=request;
      // A lost answer must not leave the page stuck.
      waiting[request]=setTimeout(function(){ endLoading(request); },8000);
      if(loading){ loading.hidden=false; }
    }
    send(d);
  }
  function setHtml(id,html){ var el=document.getElementById(id); if(el && html!==null && html!==undefined){ el.innerHTML=html; } }
  function setSelectHtml(id,html){
    var el=document.getElementById(id);
    if(!el || html===null || html===undefined || el._html===html){ return; }
    var current=el.value;
    el.innerHTML=html;
    el._html=html;
    if(current && Array.prototype.some.call(el.options,function(o){ return o.value===current; })){ el.value=current; }
  }
  function hideMenu(){
    if(menu){ menu.hidden=true; }
    if(branchMenu){ branchMenu.hidden=true; }
    if(repoMenu){ repoMenu.hidden=true; }
  }
  function hunkIndex(hunk){
    var b=hunk.querySelector('[data-hunk]');
    return b?Number(b.getAttribute('data-hunk')):-1;
  }
  function virtualState(hunk){
    var box=hunk.closest('.inline');
    return box && box._vl ? box._vl : null;
  }
  function selectedLines(hunk){
    var state=virtualState(hunk);
    if(state){
      var index=hunkIndex(hunk);
      var lines=[];
      for(var key in state.selected){
        if(state.selected[key]){
          var parts=key.split(':');
          if(Number(parts[0])===index && parts[1]!==''){ lines.push(Number(parts[1])); }
        }
      }
      return lines.sort(function(a,b){ return a-b; });
    }
    return Array.from(hunk.querySelectorAll('.dl.selected')).map(function(el){ return Number(el.getAttribute('data-line')); });
  }
  function hunkText(hunk){
    var state=virtualState(hunk);
    if(state){
      var index=hunkIndex(hunk);
      var lines=[];
      state.diffs.forEach(function(v){
        v.items.forEach(function(it){
          if(it.row && it.hunk===index && it.text!==null){ lines.push(it.text); }
        });
      });
      return lines.join('\n');
    }
    return Array.from(hunk.querySelectorAll('.dl .tx')).map(function(el){ return el.textContent; }).join('\n');
  }
  function fileInfo(el){ var f=el.closest('[data-file-sec]'); return f?{path:f.getAttribute('data-file-path'),sec:f.getAttribute('data-file-sec')}:{path:null,sec:null}; }
  function handleMenu(id){
    if(id==='select-all'){
      if(ctxTarget){
        var h=ctxTarget.closest('.hunk');
        var state=virtualState(h);
        if(state){
          var index=hunkIndex(h);
          for(var key in state.selected){
            if(Number(key.split(':')[0])===index){ state.selected[key]=true; }
          }
          h.querySelectorAll('.dl').forEach(function(el){
            if(Number(el.getAttribute('data-hunk'))===index){ el.classList.add('selected'); }
          });
        } else {
          h.querySelectorAll('.dl').forEach(function(el){ el.classList.add('selected'); });
        }
      }
      return;
    }
    if(id==='word-wrap'){
      var first=document.querySelector('.diff');
      var wrap=first?!first.classList.contains('wrap'):false;
      // Fixed row heights are only valid without wrapping: restore the rows
      // before the lines can grow, and window them again when wrapping stops.
      if(wrap){ unvirtualizeAll(); }
      document.querySelectorAll('.diff').forEach(function(el){ el.classList.toggle('wrap',wrap); });
      if(!wrap){ virtualizeAll(); }
      sendAction({t:'act',id:'word-wrap',msg:msg?msg.value:''});
      return;
    }
    var d={t:'act',id:id,msg:msg?msg.value:''};
    if(ctxTarget){
      var info=fileInfo(ctxTarget); d.path=info.path; d.sec=info.sec;
      d.line=Number(ctxTarget.getAttribute('data-line-no')||0);
      d.text=ctxTarget.querySelector('.tx')?ctxTarget.querySelector('.tx').textContent:'';
    }
    sendAction(d);
  }
  document.addEventListener('click',function(e){
    var br=e.target.closest('[data-branches]');
    if(br){ if(branchMenu){ branchMenu.hidden=!branchMenu.hidden; } return; }
    var rp=e.target.closest('[data-repos]');
    if(rp){ if(repoMenu){ repoMenu.hidden=!repoMenu.hidden; } return; }
    var mi=e.target.closest('[data-menu]');
    if(mi){ handleMenu(mi.getAttribute('data-menu')); hideMenu(); return; }
    var b=e.target.closest('[data-act]');
    if(b){
      var d={t:'act',id:b.getAttribute('data-act'),msg:msg?msg.value:''};
      ['path','sec','value','hunk','line','text'].forEach(function(k){
        var v=b.getAttribute('data-'+k);
        if(v!==null){ d[k]=(k==='hunk'||k==='line')?Number(v):v; }
      });
      if(d.id==='pull' || d.id==='push'){
        var remote=document.getElementById(d.id+'-branch');
        if(remote && remote.value){ d.value=remote.value; }
      }
      if(d.id==='stage-lines'){
        var h=b.closest('.hunk'); d.lines=selectedLines(h);
        if(d.lines.length===0){ return; }
      }
      if(d.id==='copy-hunk'){
        var h=b.closest('.hunk');
        d.id='copy';
        d.text=hunkText(h);
      }
      sendAction(d); hideMenu(); return;
    }
    var ec=e.target.closest('[data-expand-ctx]');
    if(ec){
      var block=ec.nextElementSibling;
      if(!block){ return; }
      if(!block.innerHTML){
        // The unchanged lines are not sent with the diff: the plugin sends
        // them when the block is opened.
        sendAction({t:'act',id:'expand-ctx',sec:ec.getAttribute('data-sec'),path:ec.getAttribute('data-path'),hunk:Number(ec.getAttribute('data-hunk')),from:Number(ec.getAttribute('data-from')),to:Number(ec.getAttribute('data-to'))});
        return;
      }
      block.hidden=!block.hidden;
      remeasureBox(block.closest('.inline'));
      return;
    }
    var row=e.target.closest('[data-select]');
    if(row){ send({t:'select',sec:row.getAttribute('data-sec'),path:row.getAttribute('data-path')}); return; }
    var tab=e.target.closest('[data-tab]');
    if(tab){ send({t:'tab',key:tab.getAttribute('data-tab')}); return; }
    var dl=e.target.closest('.dl');
    if(dl){
      var diff=dl.closest('.diff');
      var state=diff && diff._vl;
      var key=dl.getAttribute('data-vl-key');
      if(state && key){ state.selected[key]=!state.selected[key]; }
      dl.classList.toggle('selected');
      hideMenu(); return;
    }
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
  ['pull-branch','push-branch'].forEach(function(id){
    var el=document.getElementById(id);
    // Save the choice as soon as it changes, so the next session restores it
    // even if the user does not press Pull or Push afterwards.
    if(el){ el.addEventListener('change',function(){
      send({t:'act',id:id,value:el.value,msg:msg?msg.value:''});
      if(id==='push-branch'){
        var button=document.getElementById('push-button');
        if(button){ button.disabled=!el.value; }
      }
    }); }
  });
  // The content region is patched, never rebuilt: the page keeps the scroll
  // position, the selection and the focus, so the view does not flash.
  function resetContent(m,force){
    if(mode===m && !force){ return; }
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
      // Switching files must drop the old pane. `resetContent` is a no-op
      // when the mode is unchanged, so force the replacement here.
      resetContent('tab',true);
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
    delete box._vl;
    box._selected={};
    box.hidden=!open;
  }
  function applyChunk(sec,path,html,last){
    var box=inlineBox(sec,path);
    if(!box){ return; }
    box.insertAdjacentHTML('beforeend',html);
    // The plugin marks the final chunk: only then is the diff complete.
    if(last){ virtualizeBox(box); }
  }
  function makeHole(item){
    var hole=document.createElement('div');
    hole.className='dl-hole';
    hole.setAttribute('aria-hidden','true');
    hole.style.height=item.height+'px';
    return hole;
  }
  function makeRow(item,state){
    var tmp=document.createElement('div');
    tmp.innerHTML=item.html;
    var row=tmp.firstElementChild;
    if(row){
      row.setAttribute('data-vl-key',item.key);
      if(state.selected[item.key]){ row.classList.add('selected'); }
    }
    return row;
  }
  function measureItems(state){
    state.offsets=[];
    var total=0;
    for(var i=0;i<state.items.length;i++){
      var it=state.items[i];
      if(!it.row && it.el){
        var lines=it.el.classList.contains('ctx-lines')?it.el.querySelectorAll('.dl').length:0;
        it.height=it.el.offsetHeight||lines*ROW_HEIGHT||0;
      }
      state.offsets.push(total);
      total+=it.height||0;
    }
    state.total=total;
  }
  function showRows(state,first,last){
    for(var i=0;i<state.items.length;i++){
      var it=state.items[i];
      if(!it.row){ continue; }
      var want=i>=first && i<=last;
      if(want && !it.el){
        var row=makeRow(it,state);
        if(row && it.hole && it.hole.parentNode===state.host){
          state.host.replaceChild(row,it.hole);
          it.el=row; it.hole=null;
        }
      } else if(!want && it.el){
        if(it.el.classList.contains('selected')){ state.selected[it.key]=true; }
        var hole=makeHole(it);
        if(it.el.parentNode===state.host){
          state.host.replaceChild(hole,it.el);
          it.hole=hole; it.el=null;
        }
      }
    }
  }
  function refreshWindows(){
    var boxes=content.querySelectorAll('.inline');
    for(var b=0;b<boxes.length;b++){
      var box=boxes[b];
      if(!box._vl){ continue; }
      for(var d=0;d<box._vl.diffs.length;d++){
        var state=box._vl.diffs[d];
        if(state.diff.classList.contains('wrap')){ continue; }
        var rect=state.diff.getBoundingClientRect();
        var top=rect.top||0;
        var viewTop=0, viewBottom=window.innerHeight||600;
        // Convert the viewport (plus a small cushion) into offsets inside
        // this diff, so scrolling only swaps the rows close to the view.
        var from=viewTop-top-WINDOW_PAD, to=viewBottom-top+WINDOW_PAD;
        var first=-1,last=-1;
        for(var i=0;i<state.items.length;i++){
          var it=state.items[i];
          var start=state.offsets[i]||0;
          if(start+(it.height||0)>from && start<to){
            if(first<0){ first=i; }
            last=i;
          }
        }
        if(first!==state.first || last!==state.last){
          showRows(state,first,last);
          state.first=first; state.last=last;
        }
      }
    }
  }
  function queueWindows(){
    if(windowQueued){ return; }
    windowQueued=true;
    raf(function(){ windowQueued=false; refreshWindows(); });
  }
  function virtualizeBox(box){
    // A box whose diffs were all wrapped has no window state to keep.
    if(box && box._vl && !box._vl.diffs.length && !box.hidden){ delete box._vl; }
    if(!box || box._vl || box.hidden){ return; }
    var diffs=box.querySelectorAll('.diff');
    if(!diffs.length){ return; }
    box._selected=box._selected||{};
    var vl={diffs:[],selected:box._selected};
    for(var i=0;i<diffs.length;i++){
      var diff=diffs[i];
      if(diff.classList.contains('wrap')){ continue; }
      var host=document.createElement('div');
      host.className='vl';
      while(diff.firstChild){ host.appendChild(diff.firstChild); }
      diff.appendChild(host);
      var items=[];
      var children=Array.from(host.children);
      var widest=null,longest=-1;
      for(var j=0;j<children.length;j++){
        var el=children[j];
        if(el.classList && el.classList.contains('dl')){
          var line=el.getAttribute('data-line');
          var hunk=el.getAttribute('data-hunk');
          var tx=el.querySelector('.tx');
          var key=(hunk||'')+':'+(line===null?j:line);
          el.setAttribute('data-vl-key',key);
          var item={row:true,html:el.outerHTML,el:el,hole:null,height:ROW_HEIGHT,key:key,line:line===null?null:Number(line),hunk:hunk===null?null:Number(hunk),text:tx?tx.textContent:''};
          if(el.classList.contains('selected')){ vl.selected[key]=true; }
          if(item.text.length>longest){ longest=item.text.length; widest=item; }
          items.push(item);
        } else {
          items.push({row:false,el:el,height:el.offsetHeight||0});
        }
      }
      var state={diff:diff,host:host,items:items,offsets:[],total:0,first:-1,last:-1,selected:vl.selected};
      measureItems(state);
      // One hidden copy of the widest row keeps the horizontal scroll width.
      if(widest){
        var sizer=document.createElement('div');
        sizer.className='vl-sizer';
        sizer.setAttribute('aria-hidden','true');
        sizer.innerHTML=widest.html;
        host.appendChild(sizer);
      }
      diff._vl=state;
      vl.diffs.push(state);
    }
    box._vl=vl;
    refreshWindows();
  }
  function remeasureBox(box){
    if(!box || !box._vl){ return; }
    box._vl.diffs.forEach(measureItems);
    refreshWindows();
  }
  function virtualizeAll(){
    var boxes=content.querySelectorAll('.inline');
    for(var i=0;i<boxes.length;i++){ virtualizeBox(boxes[i]); }
  }
  function unvirtualizeAll(){
    var boxes=content.querySelectorAll('.inline');
    for(var b=0;b<boxes.length;b++){
      var box=boxes[b];
      var vl=box._vl;
      if(!vl){ continue; }
      for(var d=0;d<vl.diffs.length;d++){
        var state=vl.diffs[d];
        for(var i=0;i<state.items.length;i++){
          var it=state.items[i];
          if(it.row && it.hole){
            var row=makeRow(it,state);
            if(row && it.hole.parentNode===state.host){ state.host.replaceChild(row,it.hole); }
            it.el=row; it.hole=null;
          }
        }
        for(var c=state.host.children.length-1;c>=0;c--){
          if(state.host.children[c].classList.contains('vl-sizer')){ state.host.removeChild(state.host.children[c]); }
        }
        while(state.host.firstChild){ state.diff.appendChild(state.host.firstChild); }
        state.diff.removeChild(state.host);
        delete state.diff._vl;
      }
      delete box._vl;
    }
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
        remeasureBox(box);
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
  function resetRemoteSelects(){
    ['pull-branch','push-branch'].forEach(function(id){
      var el=document.getElementById(id);
      if(el){ el.value=''; el._html=null; }
    });
  }
  function applyState(d){
    acked=true;
    var switched=false;
    if(typeof d.repo==='string' && d.repo!==shownRepo){
      // A different repository must not keep the previous one's rows.
      shownRepo=d.repo;
      resetContent('summary',true);
      switched=true;
    }
    if(typeof d.branch==='string' && d.branch!==shownBranch){
      shownBranch=d.branch;
      switched=true;
    }
    // Choices are stored per repository and branch: never carry the old
    // selection into a different one, even when the branch name still exists.
    if(switched){ resetRemoteSelects(); }
    setHtml('repo-label',d.repo_label);
    setHtml('repo-menu',d.repo_menu);
    setHtml('branch-label',d.branch);
    setHtml('branch-menu',d.branch_menu);
    setSelectHtml('pull-branch',d.pull_menu);
    setSelectHtml('push-branch',d.push_menu);
    var pushButton=document.getElementById('push-button');
    if(pushButton){ pushButton.disabled=d.push_disabled===true; }
    setHtml('ctx',d.ctx);
    setHtml('tabs',d.tabs);
    setHtml('commit-row',d.commit);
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
      if(d.t==='chunk'){ applyChunk(d.sec,d.path,d.html,d.last===true); return; }
      if(d.t==='done'){ endLoading(d.request); return; }
      if(d.t==='ctx'){ applyCtx(d.sec,d.path,Number(d.from),Number(d.to),d.html); return; }
    });
  }
  window.addEventListener('scroll',queueWindows,true);
  window.addEventListener('resize',queueWindows);
  // The plugin answers with the whole state. The document is the same every
  // time, so the frame is never reloaded and the view never flashes.
  function requestState(force){
    if(force){ acked=false; }
    if(!acked){ send({t:'ready'}); }
  }
  function refreshOnShow(){
    // Closing and reopening the tool window reuses this frame: the script
    // does not restart, so it has to ask for a fresh state itself.
    requestState(true);
  }
  requestState();
  setTimeout(function(){ requestState(); },250);
  setTimeout(function(){ requestState(); },1000);
  document.addEventListener('visibilitychange',function(){
    if(!document.hidden){ refreshOnShow(); }
  });
  window.addEventListener('focus',refreshOnShow);
})();
