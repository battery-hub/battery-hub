// Battery Hub site: motion, the battery that follows the page, the history chart, the device search.
// Shared motion helpers. Every page is complete without them.
const LS='bh-motion';let saved=null;try{saved=localStorage.getItem(LS)}catch{}
const MOTION=saved?saved==='on':!matchMedia('(prefers-reduced-motion: reduce)').matches;
const $=(s,r=document)=>r.querySelector(s),$$=(s,r=document)=>[...r.querySelectorAll(s)];
const EASE='cubic-bezier(.2,.8,.2,1)',POP='cubic-bezier(.2,1.3,.4,1)',clamp=(v,a,b)=>Math.min(b,Math.max(a,v)),wait=(ms,f)=>setTimeout(f,ms);
document.documentElement.classList.toggle('mo',MOTION);
$$('.motion').forEach(b=>{b.textContent=MOTION?'Motion on':'Motion off';b.setAttribute('aria-pressed',MOTION);b.onclick=()=>{try{localStorage.setItem(LS,MOTION?'off':'on')}catch{}location.reload()}});
function tween(ms,fn,done){if(!MOTION){fn(1);done&&done();return}const t0=performance.now();(function f(t){const k=clamp((t-t0)/ms,0,1);fn(1-(1-k)**4);k<1?requestAnimationFrame(f):done&&done()})(t0)}
function seen(el,fn,th=.35){const o=new IntersectionObserver(e=>{if(e[0].isIntersecting){o.disconnect();fn()}},{threshold:th});o.observe(el)}
const rise=(im,d=0)=>MOTION&&im.animate([{translate:'0 50%'},{translate:'0 0'}],{duration:850,delay:d,easing:POP,fill:'backwards'});

// ---- the look: every Watcher and every face turns toward the pointer, blinks, and glances around when nothing moves
const WHO=$$('.who').map(el=>({el,x:0,y:0,tx:0,ty:0,on:true}));
if(MOTION&&WHO.length){let last=0,run=false;
 WHO.forEach(o=>new IntersectionObserver(e=>o.on=e[0].isIntersecting).observe(o.el));
 const step=()=>{let go=false;for(const o of WHO){if(!o.on)continue;o.x+=(o.tx-o.x)*.13;o.y+=(o.ty-o.y)*.13;if(Math.abs(o.tx-o.x)+Math.abs(o.ty-o.y)>.002)go=true;o.el.style.setProperty('--x',o.x.toFixed(3));o.el.style.setProperty('--y',o.y.toFixed(3))}run=go;go&&requestAnimationFrame(step)};
 const kick=()=>{if(!run){run=true;requestAnimationFrame(step)}};
 addEventListener('pointermove',e=>{last=performance.now();for(const o of WHO){if(!o.on)continue;const r=o.el.getBoundingClientRect(),dx=e.clientX-r.left-r.width/2,dy=e.clientY-r.top-r.height*.45,d=Math.hypot(dx,dy)||1,k=Math.min(1,d/260);o.tx=dx/d*k;o.ty=dy/d*k}kick()},{passive:true});
 setInterval(()=>{if(performance.now()-last<4000)return;const a=Math.random()*6.28,k=Math.random()<.35?0:.75;WHO.forEach(o=>{o.tx=Math.cos(a)*k;o.ty=Math.sin(a)*k*.7});kick()},2300);
 (function blink(){wait(2200+Math.random()*2600,()=>{const o=WHO[Math.floor(Math.random()*WHO.length)];$$('.eye',o.el).forEach(e=>e.animate([{transform:'none'},{transform:'scaleY(.06)'},{transform:'none'}],{duration:190}));blink()})})()}
// change a mascot's mood without losing the look
function mood(el,m){if(el.dataset.m===m)return;el.dataset.m=m;if(MOTION)$('.in',el).animate([{translate:'0 9%'},{translate:'0 0'}],{duration:450,easing:POP})}

// ---- battery history, drawn like the app draws it
$$('.hist').forEach(h=>{const S=JSON.parse($('script',h).textContent),svg=$('svg',h),tip=$('.tip',h),bar=$('.bar',h),dot=$('.dot',h),now=$('.now',h),pl=$('.plot',h);let D;
 const X=i=>i/(D.p.length-1)*1000,Y=v=>(100-v)*3;
 const draw=(k,anim)=>{D=S[k];$$('.seg button',h).forEach(b=>b.setAttribute('aria-pressed',b.dataset.k===k));const l='M'+D.p.map((v,i)=>X(i).toFixed(1)+' '+Y(v).toFixed(1)).join('L');const pc=[],P=D.p.map((c,i)=>({x:X(i),c}));for(let i=0;i+1<P.length;i++){const a=P[i],b=P[i+1],st=[a],add=(p,q,k)=>{const z=pc.at(-1);z&&z.k===k?z.p.push(q):pc.push({k,p:[p,q]})};if(D.c&&i>=D.c[0]&&i<D.c[1]){add(a,b,'plus');continue}
   for(const m of a.c>b.c?[45,20]:[20,45])if(m>Math.min(a.c,b.c)&&m<Math.max(a.c,b.c))st.push({x:a.x+(b.x-a.x)*(m-a.c)/(b.c-a.c),c:m});st.push(b);for(let j=0;j+1<st.length;j++){const m=(st[j].c+st[j+1].c)/2;add(st[j],st[j+1],m<=20?'low':m<=45?'mid':'high')}}
  $('.bands',h).innerHTML=pc.map(({k,p})=>{const d='M'+p.map(q=>q.x.toFixed(1)+' '+Y(q.c).toFixed(1)).join('L');return `<path class="ar k-${k}" d="${d}L${p.at(-1).x.toFixed(1)} 300L${p[0].x.toFixed(1)} 300Z"/><path class="ln k-${k}" d="${d}"/>`}).join('');now.dataset.k=D.p.at(-1)<=20?'low':D.p.at(-1)<=45?'mid':'high';
  const c=$('.ch',h);c.style.display=D.c?'':'none';if(D.c){c.setAttribute('x',X(D.c[0]));c.setAttribute('width',X(D.c[1])-X(D.c[0]))}$('.key',h).style.visibility=D.c?'visible':'hidden';
  $('.dx',h).replaceChildren(...D.t.map(t=>{const s=document.createElement('span');s.textContent=t;return s}));now.style.top=100-D.p.at(-1)+'%';$('.dx',h).classList.toggle('many',D.t.length>6);
  if(anim&&MOTION){svg.animate([{clipPath:'inset(-10% 100% -10% 0)'},{clipPath:'inset(-10% 0 -10% 0)'}],{duration:1300,easing:'cubic-bezier(.45,0,.2,1)',fill:'backwards'});now.animate([{opacity:0,scale:.4},{opacity:1,scale:1}],{duration:300,delay:1200,easing:POP,fill:'backwards'})}};
 draw('w');if(MOTION)seen(h,()=>draw('w',true));
 $$('.seg button',h).forEach(b=>b.onclick=()=>draw(b.dataset.k,true));
 const at=k=>{const n=D.p.length-1,i=Math.round(k*n),v=D.p[i],q=i/n*100;h.classList.add('on');bar.style.left=dot.style.left=q+'%';dot.style.top=100-v+'%';const ch=D.c&&i>=D.c[0]&&i<=D.c[1];dot.dataset.k=ch?'plus':v<=20?'low':v<=45?'mid':'high';const hr=D.h0+i*D.st,dd=['Tue','Wed','Thu','Fri','Sat','Sun','Mon','Tue'];
  $('b',tip).textContent=Math.round(v)+'%';$('span',tip).textContent=dd[(D.d0+Math.floor(hr/24))%8]+' '+String(Math.floor(hr%24)).padStart(2,'0')+':00'+(ch?' · Charging':'');const w=pl.clientWidth;tip.style.left=clamp(q/100*w,62,w-62)+'px'};
 pl.onpointermove=e=>{const r=pl.getBoundingClientRect();at(clamp((e.clientX-r.left)/r.width,0,1))};pl.onpointerleave=()=>h.classList.remove('on')});

if(MOTION){
 $$('.fly').forEach(f=>seen(f,()=>$$('.fr',f).forEach((r,n)=>{r.animate([{opacity:0,translate:'0 14px'},{}],{duration:420,delay:n*70,easing:EASE,fill:'backwards'});$('i',r).animate([{width:0},{}],{duration:1000,delay:120+n*90,easing:EASE,fill:'backwards'})})));
 $$('.toast').forEach(t=>seen(t.parentNode,()=>{t.animate([{transform:'translateX(calc(100% + 60px))'},{transform:'none'}],{duration:750,delay:350,easing:EASE,fill:'backwards'})}))}

// ---- calm liquid: a slow swell, a ripple when the level changes, nothing on pointer moves
function liquid(s,start){s.classList.add('live');const svg=$('.liq',s),path=$('path',svg),N=26,y=Array(N).fill(0),v=Array(N).fill(0);let W=1,H=1,lv=start,vis=true;
 const size=()=>{W=s.clientWidth;H=s.clientHeight;svg.setAttribute('viewBox',`0 0 ${W} ${H}`);draw(0)};
 const draw=t=>{const st=W/(N-1),b=H*(1-lv/100),p=y.map((q,i)=>[i*st,b+q+(MOTION&&lv<100?Math.sin(t/1300+i*.3)*2:0)]);let d=`M0 ${H}L0 ${p[0][1].toFixed(1)}`;for(let i=1;i<N-1;i++)d+=`Q${p[i][0].toFixed(1)} ${p[i][1].toFixed(1)} ${((p[i][0]+p[i+1][0])/2).toFixed(1)} ${((p[i][1]+p[i+1][1])/2).toFixed(1)}`;path.setAttribute('d',d+`L${W} ${p[N-1][1].toFixed(1)}L${W} ${H}Z`)};
 size();new ResizeObserver(size).observe(s);new IntersectionObserver(e=>vis=e[0].isIntersecting).observe(s);
 if(MOTION)(function f(t){requestAnimationFrame(f);if(!vis)return;for(let i=0;i<N;i++){const l=y[i-1]??y[i],r=y[i+1]??y[i];v[i]=(v[i]+(l+r-2*y[i])*.2-y[i]*.014)*.955}for(let i=0;i<N;i++)y[i]+=v[i];draw(t)})(0);
 return{set(n){lv=n;if(!MOTION)draw(0)},get:()=>lv,ripple(x=.5,f=5){const k=Math.round(x*(N-1));for(let q=-4;q<=4;q++)if(v[k+q]!==undefined)v[k+q]+=f*Math.exp(-q*q/6)}}}

{const s=$('.dr .tk'),L=liquid(s,100),mk=Object.fromEntries($$('.mk').map(m=>[m.dataset.k,m])),pv=$('.pv'),dc=$('.dc');let cup=false,v=100,to=100,on=false,pl=false,intro=false,K=[],cs=0;
const days=v=>{const d=Math.round(v*.14);return d+(d===1?' day left':' days left')},wide=matchMedia('(min-width:821px)');
const kf=(p,k)=>{if(p<=k[0][0])return k[0][1];for(let i=1;i<k.length;i++)if(p<=k[i][0]){const [a,x]=k[i-1],[b,y]=k[i];return x+(y-x)*(p-a)/(b-a||1)}return k.at(-1)[1]};
// where each panel arrives; the colour changes when it has covered half of the one before it
const plan=()=>{const h=innerHeight,y=k=>{const r=mk[k].getBoundingClientRect();return r.bottom+scrollY-(wide.matches?24:110)},half=h*(wide.matches?.5:.45);cs=y('plug')-half;const dwell=wide.matches?mk.hist.offsetHeight:h*.3;
 K=[[0,100],[y('app'),80],[y('tray')-half,46],[y('tray')-half+1,45],[y('tray'),38],[y('alert')-half,21],[y('alert')-half+1,20],[y('alert')-h*.2,14],[cs,14],[y('plug'),24],[y('plug')+dwell*.9,100]]};
const show=()=>{L.set(v);const H=s.clientHeight,t=$('.dry .txt',s);s.style.setProperty('--v',v+'%');const n=Math.round(v)+'%';$$('.n',s).forEach(e=>e.textContent=n);
 const [c,m,x]=cup&&v>99?['cof','happy',wide.matches?'Runs on coffee':'On coffee']:pl&&v<99.5?['lime','charge','Charging']:pl?['mint','happy','Full']:v>45?['mint','happy',days(v)]:v>20?['amber','low',days(v)]:['red','red',days(v)];
 s.style.setProperty('--c',`var(--${c})`);s.classList.toggle('ride',wide.matches&&H*(1-v/100)<t.offsetHeight+44);$$('p',s).forEach(p=>p.textContent=x);$$('.who',s).forEach(w=>mood(w,m));
 const q=pl?v:14;pv.textContent=Math.round(q)+'%';dc.style.setProperty('--p',q);dc.classList.toggle('on',q<99.5)};
const step=()=>{const d=to-v;v+=Math.abs(d)<.2?d:d*.14;show();if(v!==to)requestAnimationFrame(step);else on=false};
const P=$$('.pn'),cover=()=>P.forEach((p,i)=>{const n=P[i+1];p.style.visibility=wide.matches&&n&&n.getBoundingClientRect().top<24.5?'hidden':''});
const sc=()=>{const y=scrollY,was=pl;cover();pl=y>=cs;to=Math.round(kf(y,K)*10)/10;if(was!==pl)L.ripple(.5,-9);if(intro)return;if(!MOTION){v=to;show()}else if(!on&&(v!==to||was!==pl)){on=true;requestAnimationFrame(step)}};
// near the bottom the closing part has its own Download button: the one under the battery bows out and the battery takes its room
const cf=$('#coffee'),mug=$('.mug');new IntersectionObserver(e=>{const n=e[0].isIntersecting;if(n===cup)return;cup=n;show();L.ripple(.5,-9)},{rootMargin:'-50% 0px -50% 0px'}).observe(cf);seen(mug,()=>mug.classList.add('go'));
const ab=$('.ab');new IntersectionObserver(e=>ab.classList.toggle('gone',e[0].isIntersecting),{rootMargin:'0px 0px -90px 0px'}).observe($('.end'));
plan();sc();show();addEventListener('scroll',sc,{passive:true});addEventListener('resize',()=>{plan();sc()});document.fonts.ready.then(()=>{plan();sc()});addEventListener('load',()=>{plan();sc()});
// the hook: the battery fills once on arrival and the Watcher wakes up through all its moods
if(MOTION&&scrollY<40){intro=true;v=4;show();L.ripple(.3,-10);const t0=performance.now()+350;(function f(t){const k=clamp((t-t0)/1900,0,1);v=4+96*(k<.5?2*k*k:1-(2-2*k)**2/2);show();if(k<1&&scrollY<40)requestAnimationFrame(f);else{intro=false;sc();if(v!==to&&!on){on=true;requestAnimationFrame(step)}}})(performance.now())}
// device search over the page's own table
{const box=$('#devices'),q=$('#q'),D=$('.list'),M=$('.msg'),T=$('.tbl',D),R=$$('tr',D).map(r=>({r,td:$('td',r),b:$('th',r).textContent.toLowerCase(),t:$('td',r).textContent}));let was=false;
 const esc=s=>s.replace(/[.*+?^${}()|[\]\\]/g,'\\$&');
 const mark=(o,w)=>{o.td.textContent=o.t;if(w.length)o.td.replaceChildren(...o.t.split(new RegExp('('+w.map(esc).join('|')+')','gi')).map((p,i)=>{if(i%2===0)return p;const m=document.createElement('mark');m.textContent=p;return m}))};
 // a well-known model name on its own still leads to its maker's line; it promises nothing about that model
 const KNOWN=[[/^(g\d{3}(x|hero|lightspeed)?|mx|superlight|lightspeed|unifying|k\d{3}|m\d{3})$/,'logitech'],[/^(viper|deathadder|basilisk|naga|orochi|cobra|blackwidow|blackshark|kraken|barracuda|huntsman)$/,'razer'],[/^(arctis|aerox|rival|prime|apex|nova)$/,'steelseries'],[/^(pulsefire|cloud|alloy)$/,'hyperx'],[/^(dualsense|dualshock|ps4|ps5)$/,'playstation'],[/^(joycon|joy-con|switch)$/,'nintendo'],[/^(steamdeck|steam)$/,'valve'],[/^(airpods|buds|beats)$/,'bluetooth']];
 const maker=x=>(KNOWN.find(k=>k[0].test(x))||[0,x])[1];
 q.oninput=()=>{const w=q.value.toLowerCase().split(/\s+/).filter(x=>x.length>1),on=w.length>0;box.classList.toggle('srch',on);if(on!==was)D.open=on;was=on;
  let hit=on?R.filter(o=>w.every(x=>(o.b+' '+o.t.toLowerCase()).includes(x))):R,miss=on&&!hit.length;
  const kn=w.map(maker).filter((x,i)=>x!==w[i]),mk=kn.length?kn:w;if(miss)hit=R.filter(o=>mk.some(x=>o.b.split(/[^a-z0-9]+/).includes(x)));
  R.forEach(o=>{o.r.hidden=!hit.includes(o);mark(o,on?w:[])});T.scrollTop=0;T.hidden=!hit.length;
  M.textContent=!miss?'':hit.length?'That name isn’t in the list, but it may still work. This is what works from this maker:':'That name isn’t in the list, but it may still work. Install the app and open Add device to find out.';plan()}}
// "Does it work with your device?" lands in the search box (not on phones, where the keyboard would cover the list)
$$('a[href="#devices"]').forEach(a=>a.addEventListener('click',()=>{if(matchMedia('(hover:hover) and (min-width:821px)').matches)wait(60,()=>$('#q').focus({preventScroll:true}))}));
// a phone cannot run the installer: there the download buttons share the page's address, or copy it
if(/Android|iPhone|iPad|iPod/.test(navigator.userAgent)||(/Macintosh/.test(navigator.userAgent)&&navigator.maxTouchPoints>1)){const URL_='https://battery-hub.github.io/battery-hub/';
 $$('.btn[href*="apps.microsoft.com"]').forEach(l=>l.style.display='none');
 $$('.dl').forEach(l=>{const t=l.classList.contains('nd')?'Send to PC':'Send to my PC';l.classList.remove('dl');l.textContent=t;l.href=URL_;l.dataset.goatcounterClick='send-to-pc';l.setAttribute('role','button');l.setAttribute('aria-live','polite');
  const say=x=>{l.textContent=x;wait(2600,()=>l.textContent=t)},copy=()=>navigator.clipboard.writeText(URL_).then(()=>say('Link copied'));
  l.addEventListener('click',e=>{e.preventDefault();const s=navigator.share?navigator.share({title:'Battery Hub for Windows',url:URL_}).catch(x=>{if(x.name!=='AbortError')return copy()}):Promise.resolve().then(copy);s.catch(()=>location.href=URL_)})})}
// every download button gets the newest installer; the links in the page are the fallback
fetch('https://api.github.com/repos/battery-hub/battery-hub/releases/latest').then(r=>r.json()).then(j=>{const a=(j.assets||[]).find(x=>/^Battery-Hub-Installer-.*\.exe$/.test(x.name));if(a)$$('.dl').forEach(l=>l.href=a.browser_download_url)}).catch(()=>{})
}
