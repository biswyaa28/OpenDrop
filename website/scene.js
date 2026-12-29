(() => {
  const $ = selector => document.querySelector(selector);
  const hero = $('.hero'), model = $('.models'), nav = $('.nav');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const motion = $('#motion'), reverse = $('#reverse');
  const track = $('#stream'), routeLength = track.getTotalLength();
  const packets = [...document.querySelectorAll('.packet')];
  const lights = [...document.querySelectorAll('.pathway circle')];
  const meter = $('#meter'), percent = $('.ring b'), bar = $('.sent-bar i');
  const laptop = $('.send-status'), phone = $('.receive-status');
  let paused = reduced.matches, backward = false, elapsed = 0, visible = true;
  let frameId, previous, progress = -1, drag, poseRaf, yaw = 0, pitch = 0, x = 0, y = 0;
  const clamp = (v, limit) => Math.max(-limit, Math.min(limit, v));
  const dropAngle = () => yaw + x*2 + (paused ? 0 : (backward ? -1 : 1) * (5 + 3 * Math.sin(elapsed / 1000)));

  for (const row of ['•••••••••••••','`1234567890-=←','⇥QWERTYUIOP[]\\','⇪ASDFGHJKL;\'↵','⇧ZXCVBNM,./⇧','•••⌘ ⌘••••']) {
    const line = document.createElement('span');
    for (const key of row) {
      const cap = document.createElement('i');
      cap.textContent = key;
      line.append(cap);
    }
    $('.keys').append(line);
  }

  // Orthographic surface of revolution: each scanline of the chrome drop
  // is a circular cross section. Reproject the texture when the face turns.
  // The original render stays in place until the texture has decoded.
  let turnDrop = () => {};
  const image = $('.mascot');
  image.decode().then(() => {
    const canvas = document.createElement('canvas');
    const width = canvas.width = Math.max(1, Math.round(image.naturalWidth / 2));
    const height = canvas.height = Math.max(1, Math.round(image.naturalHeight / 2));
    const context = canvas.getContext('2d');
    context.drawImage(image, 0, 0, width, height);
    const texture = context.getImageData(0, 0, width, height).data;
    const output = context.createImageData(width, height);
    output.data.set(texture);
    const surface = [];
    for(let row = 0; row < height; row++) {
      const offset = row * width;
      let left = 0, right = width-1;
      while(left < right && texture[(offset+left)*4] < 90) left++;
      while(right > left && texture[(offset+right)*4] < 90) right--;
      const radius = (right-left)/2;
      const center = left+radius;
      for(let col = left; col <= right; col++) {
        const dx = col-center;
        const depth = Math.sqrt(radius*radius - dx*dx);
        surface.push({pixel:4*(offset+col), rowOffset:offset, col, left, right, dx, depth});
      }
    }
    let lastAngle;
    turnDrop = angle => {
      const degrees = Math.round(angle*2)/2;
      if(degrees === lastAngle) return;
      lastAngle = degrees;
      const sin = Math.sin(degrees*Math.PI/180), cos = Math.cos(degrees*Math.PI/180);
      for(const {pixel,rowOffset,col,left,right,dx,depth} of surface) {
        const srcCol = Math.max(left, Math.min(right, col + Math.round(dx*(cos-1) - depth*sin)));
        const source = 4*(rowOffset + srcCol);
        const tone = texture[source];
        output.data[pixel] = output.data[pixel+1] = output.data[pixel+2] = tone;
      }
      context.putImageData(output,0,0);
    };
    turnDrop(dropAngle());
    canvas.className = 'mascot';
    image.replaceWith(canvas);
  }).catch(() => { /* Keep the static texture on restricted canvases. */ });

  // The mesh is drawn in a single pass. Cache the stars and stop off screen.
  const field = $('#field'), ctx = field.getContext('2d');
  let w, h, stars = [], lastField = -100;
  function resize() {
    w = hero.clientWidth; h = hero.clientHeight;
    if(!w || !h) return;
    const ratio = Math.min(devicePixelRatio, 2);
    field.width = w * ratio; field.height = h * ratio;
    ctx.setTransform(ratio,0,0,ratio,0,0);
    stars = Array.from({length:Math.round(w*h/3100)}, () => [Math.random()*w,Math.random()*h,Math.random()*1.55]);
    drawField();
  }
  function drawField() {
    ctx.clearRect(0,0,w,h);
    ctx.fillStyle = document.documentElement.dataset.theme === 'paper' ? '#111' : '#fff';
    for(const [sx,sy,size] of stars){
      ctx.globalAlpha = .1 + size*.2;
      ctx.fillRect(sx,sy,size,size);
    }
    const t = elapsed/4800;
    for(let z=0;z<35;z++) {
      const depth = z/35;
      ctx.globalAlpha = (1-depth)*.31;
      for(let i=0;i<w;i+=7){
        const k = i/w;
        const wave = Math.sin(k*7 + t + depth*2)*36 + Math.sin(k*12 - t + depth)*18;
        const base = h*(w<860 ? .31 : .84) - 140*k**5;
        const r = (1-depth*.58)*1.35;
        ctx.fillRect(i,base+wave+z*4,r,r);
      }
    }
  }
  function render() {
    const s = elapsed/1000;
    const value = Math.min(100, Math.floor(((s+6.4)%11.5)*10));
    if(progress !== value){
      const statusChanged = progress < 0 || (value === 100) !== (progress === 100);
      progress = value;
      meter.setAttribute('stroke-dasharray', value+' 100');
      percent.textContent = value+'%';
      bar.style.width = value+'%';
      if(statusChanged) {
        laptop.textContent = value === 100 ? 'Complete' : backward ? 'Receiving…' : 'Sending…';
        phone.textContent = value === 100 ? 'Complete' : backward ? 'Sending…' : 'Receiving…';
      }
    }
    packets.forEach((icon,i) => {
      const point = track.getPointAtLength(routeLength*(.236+i*.256+.017*Math.sin(s*1.4-i)));
      icon.style.left = point.x/7.2+'%';
      icon.style.top = (point.y+Math.sin(s*1.6+i)*4)/5.4+'%';
    });
    lights.forEach((light,i) => {
      const distance = (s*.38+i/3)%1;
      const point = track.getPointAtLength((backward ? 1-distance : distance)*routeLength);
      light.setAttribute('cx',point.x); light.setAttribute('cy',point.y);
      light.style.opacity = value===100 ? 0 : Math.sin(distance*Math.PI);
    });
    if(elapsed-lastField>60){
      drawField();
      turnDrop(dropAngle());
      lastField=elapsed;
    }
  }
  function pose() {
    poseRaf = null;
    turnDrop(dropAngle());
    model.style.setProperty('--yaw',yaw+x+'deg');
    model.style.setProperty('--pitch',pitch+y+'deg');
  }
  function schedulePose() {
    if(!poseRaf) poseRaf = requestAnimationFrame(pose);
  }
  function tick(now){
    frameId = null;
    if(!visible || paused) return;
    elapsed += previous ? Math.min(60,now-previous) : 0;
    previous = now;
    render();
    frameId = requestAnimationFrame(tick);
  }
  function sync(){
    previous = null;
    hero.classList.toggle('paused',paused);
    motion.setAttribute('aria-label',paused?'Play animation':'Pause animation');
    motion.querySelector('path').setAttribute('d',paused?'M6 3v18l15-9z':'M6 4h4v16H6zm8 0h4v16h-4z');
    if(!frameId && visible && !paused) frameId = requestAnimationFrame(tick);
  }
  function swap(){
    backward = !backward;
    reverse.classList.toggle('swap',backward);
    $('#sceneStatus').textContent = 'Simulating a file transfer from '+(backward?'Android to MacBook':'MacBook to Android');
    progress=-1; elapsed = paused ? 0 : 5100; lastField = -100;
    render();
  }
  reverse.onclick = swap;
  motion.onclick = () => {paused=!paused;sync()};
  $('#reset').onclick = () => {yaw=pitch=x=y=0;pose()};
  let moved = false;
  model.onpointerdown = e => {
    moved=false;
    drag = {x:e.clientX,y:e.clientY,yaw,pitch};
    try { model.setPointerCapture(e.pointerId); } catch {}
  };
  model.onpointermove = e => {
    if(drag){
      const dx=e.clientX-drag.x, dy=e.clientY-drag.y;
      if(!moved && Math.hypot(dx,dy)>5){ moved=true; x=y=0; }
      if(moved){
        yaw=clamp(drag.yaw+dx*.14,17); pitch=clamp(drag.pitch-dy*.08,8);
        schedulePose();
      }
    } else if(!paused && e.pointerType==='mouse'){
      const b = model.getBoundingClientRect();
      if(!b.width || !b.height) return;
      x=((e.clientX-b.left)/b.width-.5)*7; y=(.5-(e.clientY-b.top)/b.height)*5;
      schedulePose();
    }
  };
  model.onpointerup=model.onpointercancel=()=>{drag=null};
  model.onpointerleave=()=>{if(!drag && (x||y)){x=y=0;schedulePose();}};
  model.onclick=e=>{if(!e.detail || !moved) swap()};
  model.onkeydown=e=>{
    if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    yaw=clamp(yaw+(e.key==='ArrowRight'?4:e.key==='ArrowLeft'?-4:0),17);
    pitch=clamp(pitch+(e.key==='ArrowUp'?2:e.key==='ArrowDown'?-2:0),8);
    pose();
  };
  function scroll(){nav.classList.toggle('scrolled',scrollY>30)}
  addEventListener('scroll',scroll,{passive:true});scroll();
  addEventListener('resize',resize);
  new MutationObserver(drawField).observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
  reduced.addEventListener('change',()=>{paused=reduced.matches;sync()});
  if('IntersectionObserver' in window) new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;sync()}).observe(hero);
  resize();render();sync();
})();
