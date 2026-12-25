// The first screen: the logo as a solid piece of glass, with each app's traffic passing through it as light.
// Plain WebGL2, no library. It stops drawing when off screen, and lowers its own resolution if the PC struggles.
const Glass = (() => {
const VERT = `#version 300 es
in vec2 a;void main(){gl_Position=vec4(a,0,1);}`;
const FRAG = `#version 300 es
precision highp float;
uniform vec2 R;      // canvas size in CSS px
uniform float K;     // device px per CSS px
uniform float T;     // seconds
uniform vec3 G;      // logo centre x, y and height
uniform vec2 A;      // yaw, pitch
uniform vec2 M;      // light position, -1 to 1
uniform vec2 F;      // where lanes start and finish fanning out
uniform float E;     // where lanes end
uniform vec2 N;      // how softly they start and end
uniform vec4 L[4];   // left y, y at the logo, power, start x
uniform vec4 D[4];   // stop x, dark from, dark to, blocked 0..1
uniform sampler2D S; // distance to the logo's outline, and the direction away from it
out vec4 o;
const float TH=.115,RD=.034,CAM=3.4;
const vec3 RED=vec3(1.,.27,.22);
float sd(vec2 p){return texture(S,p/1.5+.5).r;}
vec2 body(vec3 p){return vec2(sd(p.xy)+RD,abs(p.z)-TH+RD);}
float map(vec3 p){vec2 w=body(p);return min(max(w.x,w.y),0.)+length(max(w,0.))-RD;}
float speed(float w){return mix(70.,300.,w);}
float span(int i){return 380.+float(i)*46.;}
float phase(float x,int i){return fract((x-T*speed(L[i].z))/span(i)+float(i)*.37);}
// x: white light, y: soft white glow, z: red where light lands, w: red spreading from there
// at: the pixel being drawn. Past the wall, a blocked lane isn't reflected or bent back into view.
vec4 lanes(vec2 p,float at){
  vec4 s=vec4(0);
  for(int i=0;i<4;i++){
    float u=clamp((p.x-F.x)/(F.y-F.x),0.,1.),k=u*u*(3.-2.*u),dy=L[i].y-L[i].x,w=L[i].z;
    float m=dy*6.*u*(1.-u)/(F.y-F.x),d=(p.y-L[i].x-dy*k)/sqrt(1.+m*m);
    float ph=phase(p.x,i),c=pow(ph,4.5)*smoothstep(1.,.98,ph),cs=pow(ph,3.)*smoothstep(1.,.80,ph);
    float open=1.-smoothstep(D[i].z-60.,D[i].z,p.x);
    float ends=smoothstep(L[i].w,L[i].w+N.x,p.x)*(1.-smoothstep(E-N.y,E,p.x));
    // The bright core runs right up to the wall. The soft halo fades out before it.
    float v=ends*(1.-smoothstep(D[i].y-2.,D[i].y+2.,p.x)*open),vs=ends*(1.-smoothstep(D[i].y-110.,D[i].y-4.,p.x)*open);
    float wd=.8+w*2.6;
    float hide=1.-D[i].w*step(D[i].x+30.,at);v*=hide;vs*=hide;
    s.x+=v*exp(-d*d/(wd*wd))*(.24+c*1.5)+vs*(exp(-d*d/(90.+700.*w))*cs*.26);
    s.y+=vs*exp(-abs(d)/46.)*(.10+cs*.6)*(.4+w);
    if(D[i].w>.001){
      float r=length(p-vec2(D[i].x,L[i].y)),h=exp(-(1.-phase(D[i].x,i))*5.);
      float a=D[i].w*(.5+.8*h);
      float wide=r/(.095*G.z);
      s.z+=a*(1.7*pow(1.+r*r/22.,-1.15)+.30*exp(-r*r/700.));
      s.w+=a*exp(-.5*wide*wide);
    }
  }
  return s;
}
float box(float v,float c,float w,float e){return smoothstep(w+e,w,abs(v-c));}
float room(vec3 r){ // a dark studio with three lamps
  float a=box(r.x*.55+r.y*.85,.62+M.y*.18,.10,.16)*1.1;
  float b=box(r.x*.9-r.y*.25,-.70+M.x*.25,.05,.10)*.9;
  float c=box(r.x*.8+r.y*.2,.86+M.x*.15,.03,.07)*.8;
  return a+b+c+.10*smoothstep(-.4,1.,r.y);
}
void main(){
  vec2 p=vec2(gl_FragCoord.x,R.y*K-gl_FragCoord.y)/K;
  vec4 l=lanes(p,p.x);
  vec2 q=(p-G.xy)/G.z*vec2(1,-1);
  float back=exp(-dot(q,q)*1.9);
  vec3 col=vec3(.0275,.0275,.0314)+vec3(.052,.052,.058)*back+l.x+RED*(l.z+l.w*.07);
  if(dot(q,q)<.72){
    float cy=cos(A.x),sy=sin(A.x),cx=cos(A.y),sx=sin(A.y);
    mat3 m=mat3(cy,0,-sy,0,1,0,sy,0,cy)*mat3(1,0,0,0,cx,sx,0,-sx,cx);
    vec3 ro0=vec3(0,0,CAM),rd0=normalize(vec3(q,-CAM)),ro=ro0*m,rd=rd0*m; // v*m is the inverse turn
    float t=CAM-.8,mn=1e3,bt=t;
    for(int i=0;i<46;i++){float d=map(ro+rd*t);if(d<mn){mn=d;bt=t;}if(d<.0006||t>CAM+.8)break;t+=max(d*.92,.001);}
    float px=1.2/(G.z*K),cov=clamp(1.5-mn/px,0.,1.);
    col+=RED*l.w*exp(-mn/.013)*.42; // red gathers along the edge it hit, on both sides of it
    if(cov>0.){
      vec3 h=ro+rd*bt;vec2 w=body(h),g=texture(S,h.xy/1.5+.5).gb;g/=max(length(g),1e-5);
      vec3 n=w.x>0.||w.y>0.?vec3(g*max(w.x,0.),sign(h.z)*max(w.y,0.)):w.x>w.y?vec3(g,0):vec3(0,0,sign(h.z));
      n=m*normalize(n+vec3(0,0,1e-5));
      vec3 f=refract(rd0,n,.67),r=reflect(rd0,n);
      vec2 bp=p+vec2(f.x,-f.y)/max(-f.z,.25)*.30*G.z;
      vec4 b=lanes(bp,p.x);
      float fr=.05+.95*pow(1.-clamp(dot(n,-rd0),0.,1.),3.5);
      // light picked up inside the glass, plus a slow gradient so flat faces never look flat
      float face=.045+.075*smoothstep(-.6,.6,h.y-h.x*.5)+.05*smoothstep(.7,0.,length(q-M*vec2(.5,-.5)));
      vec3 gl=vec3(face*1.15)+b.x*1.05+b.y*.42+l.y*.20+RED*(l.z*.9+l.w*(.15+fr*.35+.42*exp(min(sd(h.xy),0.)/.035)));
      gl+=mix(vec3(1),vec3(1.15,.5,.45),clamp(l.w,0.,.85))*room(r)*(.16+fr*1.25)+pow(1.-abs(dot(n,-rd0)),2.)*.10;
      col=mix(col,gl,cov);
    }
  }
  // settle into the page colour at the bottom, so the picture has no edge
  col=mix(vec3(.0275,.0275,.0314),col,smoothstep(0.,140.,R.y-p.y));
  col=1.-exp(-col*1.25);
  col+=(fract(sin(dot(gl_FragCoord.xy,vec2(12.9898,78.233)))*43758.5453)-.5)/255.;
  o=vec4(col,1);
}`;
// The logo, in its own units (656 x 692)
const POLY = [[[185,166],[395,166],[841,858],[631,858]],[[700,367],[602,367],[602,166],[833,166],[833,469],[734.7,627.9],[667.5,523.7],[700,471]],[[326,657],[424,657],[424,858],[193,858],[193,555],[291.3,396.1],[358.5,500.3],[326,553]]].map((s) => s.map(([x, y]) => [(x - 513) / 692, (512 - y) / 692]));
const outline = (x, y) => {
  let best = 1e9, inside = false, nx = 0, ny = 0;
  for (const s of POLY) {
    let c = false;
    for (let i = 0, j = s.length - 1; i < s.length; j = i++) {
      const [ax, ay] = s[j], [bx, by] = s[i], ex = bx - ax, ey = by - ay;
      const k = Math.max(0, Math.min(1, ((x - ax) * ex + (y - ay) * ey) / (ex * ex + ey * ey)));
      const vx = x - ax - ex * k, vy = y - ay - ey * k, v = vx * vx + vy * vy;
      if (v < best) { best = v; nx = vx; ny = vy; }
      if ((ay > y) !== (by > y) && x < ex * (y - ay) / ey + ax) c = !c;
    }
    inside ||= c;
  }
  const d = Math.sqrt(best) || 1e-9, side = inside ? -1 : 1;
  return [d * side, nx / d * side, ny / d * side];
};
const dist = (x, y) => outline(x, y)[0];
// Where the turned logo's left edge is on screen at height y, so light always lands exactly on it
const TH = 0.115, CAM = 3.4;
function wallAt(y, yaw, pitch) {
  const cy = Math.cos(yaw), sy = Math.sin(yaw), cx = Math.cos(pitch), sx = Math.sin(pitch);
  const flat = ([x, v], z) => { const b = cx * v - sx * z, c = sx * v + cx * z, d = CAM / (CAM + sy * x - cy * c); return [(cy * x + sy * c) * d, b * d]; };
  let left = 1;
  const edge = (a, b) => { if ((a[1] > y) !== (b[1] > y)) left = Math.min(left, a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1])); };
  for (const s of POLY) {
    const f = s.map((p) => flat(p, TH)), k = s.map((p) => flat(p, -TH));
    s.forEach((_, i) => { const j = (i + 1) % s.length; edge(f[i], f[j]); edge(k[i], k[j]); edge(f[i], k[i]); });
  }
  return left;
}

function start(canvas, stage, measure) {
  const gl = canvas.getContext('webgl2', { antialias: false, alpha: false, powerPreference: 'high-performance' });
  if (!gl) return null;
  const prog = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]]) {
    const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) { console.warn(gl.getShaderInfoLog(s)); return null; }
    gl.attachShader(prog, s);
  }
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return null;
  gl.useProgram(prog);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const at = gl.getAttribLocation(prog, 'a'); gl.enableVertexAttribArray(at); gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
  const N = 384, field = new Float32Array(N * N * 4);
  for (let j = 0; j < N; j++) for (let i = 0; i < N; i++) field.set(outline(((i + 0.5) / N - 0.5) * 1.5, ((j + 0.5) / N - 0.5) * 1.5), (j * N + i) * 4);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, N, N, 0, gl.RGBA, gl.FLOAT, field);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
  const U = (n) => gl.getUniformLocation(prog, n), u = {};
  for (const n of ['R', 'K', 'T', 'G', 'A', 'M', 'F', 'E', 'N', 'L', 'D']) u[n] = U(n);

  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let W = 1, H = 1, quality = 1, geo = null, seen = true, raf = 0, last = 0, slow = 0, count = 0, clock = 20;
  let mx = 0, my = 0, ex = 0, ey = 0;
  const born = performance.now();
  const flips = [0, 0, 0, 0].map(() => ({ off: false, at: -1e9 }));

  function layout() {
    const c = canvas.getBoundingClientRect(), s = stage.getBoundingClientRect();
    W = c.width; H = c.height;
    const wide = innerWidth > 940;
    const size = Math.min(s.height * (wide ? 0.74 : 0.84), s.width * (wide ? 0.84 : 0.72), 820);
    const gx = s.left - c.left + s.width * (wide ? 0.47 : 0.5), gy = s.top - c.top + s.height * (wide ? 0.5 : 0.52);
    const ys = [0.34, 0.12, -0.11, -0.35];
    const m = measure(c, wide);
    geo = { gx, gy, size, F: wide ? [m.x + 30, gx - size * 0.42] : [-20, -10], E: m.end ?? W,
      lanes: ys.map((y, i) => ({ y: gy - y * size, left: wide ? m.ys[i] : gy - y * size, h: y, start: wide ? m.x + 14 : 0 })),
      N: [wide ? 50 : W * 0.3, m.end ? 60 : W * 0.16] };
    measure.place?.(geo.lanes.map((l) => l.y));
    // Draw at up to twice the size and let the browser shrink it: that is what keeps edges smooth
    const d = Math.min(2, Math.sqrt(6e6 / (W * H))) * quality;
    canvas.width = Math.round(W * d); canvas.height = Math.round(H * d);
    gl.viewport(0, 0, canvas.width, canvas.height);
    if (still.matches) draw(performance.now());
  }
  function draw(ms) {
    if (!geo) return;
    const g = geo, k = canvas.width / W, L = [], D = [], now = still.matches ? 1e9 : ms;
    const intro = still.matches ? 1 : 1 - Math.pow(1 - Math.min(1, (ms - born) / 1800), 4);
    const turn = Math.min(1, scrollY / H);
    const yaw = -0.36 + ex * 0.28 + Math.sin(clock * 0.35) * 0.05 - (1 - intro) * 1.1 + turn * 0.7, pitch = 0.13 + ey * 0.16 + Math.cos(clock * 0.28) * 0.03;
    g.lanes.forEach((l, i) => {
      const stop = g.gx + (wallAt(l.h, yaw, pitch) + 0.004) * g.size;
      const f = flips[i], s = (now - f.at) / 1000, reach = stop + Math.max(0, s) * 1500, p = LEVEL[i];
      L.push(l.left, l.y, p, l.start);
      // Blocking: the light past the wall runs off. Allowing: it runs back in.
      if (f.off) D.push(stop, stop, reach + 60, Math.min(1, Math.max(0, s * 3)));
      else D.push(stop, reach, 1e6, Math.max(0, 1 - s * 4));
    });
    gl.uniform2f(u.R, W, H); gl.uniform1f(u.K, k); gl.uniform1f(u.T, clock);
    gl.uniform3f(u.G, g.gx, g.gy, g.size);
    gl.uniform2f(u.A, yaw, pitch);
    gl.uniform2f(u.M, ex, ey); gl.uniform2f(u.F, g.F[0], g.F[1]); gl.uniform1f(u.E, g.E); gl.uniform2f(u.N, g.N[0], g.N[1]);
    gl.uniform4fv(u.L, L); gl.uniform4fv(u.D, D);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
  const LEVEL = [1, 0.5, 0.26, 0.08];
  function loop(ms) {
    raf = 0;
    if (!seen || document.hidden || still.matches) { last = 0; return; }
    raf = requestAnimationFrame(loop);
    const dt = last ? ms - last : 16; last = ms;
    clock += Math.min(dt, 50) / 1000;
    const ease = 1 - Math.exp(-Math.min(dt, 50) / 140);
    ex += (mx - ex) * ease; ey += (my - ey) * ease;
    draw(ms);
    // Too slow for this PC? Draw fewer pixels, not fewer frames.
    if (dt < 250) { slow += dt; if (++count === 45) { if (slow / count > 18.5 && quality > 0.4) { quality *= 0.78; layout(); } slow = count = 0; } }
  }
  const wake = () => { if (!raf) raf = requestAnimationFrame(loop); };
  const io = new IntersectionObserver((e) => { seen = e[0].isIntersecting; if (seen) wake(); }); io.observe(canvas);
  const ro = new ResizeObserver(layout); ro.observe(canvas);
  document.fonts?.ready.then(layout);
  document.addEventListener('visibilitychange', wake);
  still.addEventListener('change', () => { layout(); wake(); });
  addEventListener('pointermove', (e) => { if (e.pointerType !== 'mouse') return; mx = e.clientX / innerWidth * 2 - 1; my = e.clientY / innerHeight * 2 - 1; }, { passive: true });
  canvas.addEventListener('webglcontextlost', () => { seen = false; canvas.hidden = true; document.documentElement.classList.add('nogl'); });
  layout(); wake();
  return { set(i, off, quick) { if (flips[i].off === off) return; flips[i] = { off, at: quick ? -1e9 : performance.now() }; if (still.matches) draw(performance.now()); } };
}
return { start };
})();
