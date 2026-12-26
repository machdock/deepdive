// The sea behind the page: one full-screen shader.
// It draws the sky, the waterline, the two headlines that sit in the water, light, bubbles and the dark.
(() => {
  const FRAG = `
precision highp float;
uniform vec2 R; uniform float P,T,D,W,K; uniform vec4 Q; uniform vec3 S; uniform sampler2D X;
float h1(float n){return fract(sin(n)*43758.5453);}
float h2(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float n1(float x){float i=floor(x),f=fract(x);f=f*f*(3.-2.*f);return mix(h1(i),h1(i+1.),f);}
float n2(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);
  return mix(mix(h2(i),h2(i+vec2(1,0)),f.x),mix(h2(i+vec2(0,1)),h2(i+vec2(1,1)),f.x),f.y);}
vec3 ramp(float d){
  vec3 c=mix(vec3(.46,.86,.94),vec3(.24,.71,.87),smoothstep(0.,.18,d));
  c=mix(c,vec3(.07,.46,.69),smoothstep(.15,.40,d));
  c=mix(c,vec3(.03,.27,.46),smoothstep(.38,.56,d));
  c=mix(c,vec3(.015,.115,.21),smoothstep(.54,.76,d));
  return mix(c,vec3(.004,.028,.052),smoothstep(.74,.98,d));}
float wave(float x,float t){
  float w=sin(x*.0061+t*.7)*9.+sin(x*.0137-t*1.05)*5.+sin(x*.031+t*1.7)*1.8;
  float a=abs(x-S.x);                       // the splash runs outwards from where the cursor went in
  return w+S.z*sin(a*.03-S.y*7.)*exp(-a*.0035)*exp(-S.y*1.5)*smoothstep(0.,1.,S.y*900./(a+60.));}
float web(vec2 p){                          // light net under the surface
  p-=250.;vec2 i=p;float c=1.;
  for(int n=0;n<4;n++){float t=T*.5*(1.-3.5/float(n+1));
    i=p+vec2(cos(t-i.x)+sin(t+i.y),sin(t-i.y)+cos(t+i.x));
    c+=1./length(vec2(p.x/(sin(i.x+t)/.005),p.y/(cos(i.y+t)/.005)));}
  c=1.17-pow(c/4.,1.4);return pow(abs(c),8.);}
float dots(vec2 p,float cell,float rise,float amount,float size,float rim){
  p.y+=T*rise;vec2 g=floor(p/cell),f=fract(p/cell)-.5;float k=h2(g);
  if(k>amount)return 0.;
  float r=size*(.35+.65*h2(g+7.));vec2 o=(vec2(h2(g+1.),h2(g+2.))-.5)*.6;
  o.x+=sin(T*.8+k*60.)*.08;float d=length(f-o)*cell;
  float body=smoothstep(r+1.,r-1.,d);
  return rim>.5?body*(.18+.8*smoothstep(r*.55,r,d))+.7*smoothstep(r*.3+.8,r*.3-.8,length((f-o)*cell+r*.38)):smoothstep(r+1.,0.,d);}
void main(){
  vec2 p=vec2(gl_FragCoord.x,R.y-gl_FragCoord.y)/P,V=R/P;
  float front=p.y-W-wave(p.x,T),back=p.y-W+16.-wave(p.x*1.25+400.,T*.8)*.8;
  vec3 c;vec2 q=p;float under=step(0.,front),lit=0.;
  if(front<0.){
    float y=clamp(p.y/V.y,0.,1.);
    c=mix(vec3(.80,.93,.975),vec3(.965,.993,1.),y);
    vec2 k=p*vec2(.0026,.0052)+vec2(T*.045,0.);          // clouds that drift by
    k+=.55*vec2(n2(k*1.7+4.),n2(k*1.7+T*.03));
    float cl=n2(k)*.5+n2(mat2(1.6,1.2,-1.2,1.6)*k+3.)*.27+n2(mat2(1.4,3.7,-3.7,1.4)*k)*.15+n2(k*8.3+9.)*.08;
    c=mix(c,vec3(.70,.88,.95),(1.-y)*.45);
    c=mix(c,vec3(1.),smoothstep(.40,.66,cl)*.95);
    if(back>0.)c=mix(vec3(.72,.94,.97),vec3(.44,.81,.90),clamp(back/34.,0.,1.));
  }else{
    float d=clamp(D+(p.y-max(W,0.))/V.y*.13,0.,1.);
    c=ramp(d);
    float shallow=exp(-D*3.6);
    float a=(p.x-V.x*.72)/(p.y-min(W,0.)+V.y*.75);
    float ray=n1(a*9.+T*.10)*n1(a*21.-T*.13+9.);
    float low=1.-clamp((p.y-max(W,0.))/V.y,0.,1.)*.8;
    c+=vec3(.55,.85,.85)*ray*ray*1.25*low*shallow;
    if(W>-V.y*.5){
      float net=web(p*vec2(.0125,.019));
      lit=min(net,1.)*exp(-front/210.)*shallow;c+=vec3(.75,.95,.9)*lit*.55;
      c=mix(c,vec3(.86,.985,1.),exp(-front/9.)*.75);
    }
    float bub=dots(p,190.,34.,.32,9.,1.)+dots(p+77.,120.,22.,.26,5.,1.);
    c+=vec3(.7,.95,1.)*bub*.42*exp(-D*2.6)*smoothstep(4.,60.,front);
    float snow=dots(p,64.,-7.,.5,1.7,0.)+dots(p+31.,41.,-4.,.4,1.1,0.);
    c+=vec3(.45,.75,.85)*snow*.42*smoothstep(.3,.8,D);
    float g=smoothstep(8.,90.,front);
    q.x+=(sin(p.y*.030+T*1.5)*9.+sin(p.y*.071-T*2.1)*3.5)*g-5.*under;
    q.y+=sin(p.x*.017+T*1.2)*5.*g;
  }
  if(K>.5){
    // The word floats: it rocks and lifts a little with the swell.
    vec2 m0=Q.xy+Q.zw*.5,o=q-m0;float an=sin(T*.62)*.011;
    q=m0+vec2(o.x+o.y*an,o.y-o.x*an)+vec2(sin(T*.41)*4.,sin(T*.93)*min(8.,Q.w*.02));
    vec2 u=(q-Q.xy)/Q.zw;
    if(u.x>0.&&u.x<1.&&u.y>0.&&u.y<1.){
      float m=texture2D(X,u).a;
      vec3 ink=vec3(.012,.066,.10);
      if(under>.5)ink=mix(ink,c,.10)+vec3(.35,.75,.8)*lit*.55;
      c=mix(c,ink,m);
    }
  }
  if(abs(front)<1.2)c=mix(c,vec3(1.),.8);
  c+=(h2(gl_FragCoord.xy)-.5)/255.;
  gl_FragColor=vec4(c,1.);
}`;
  const cv = document.getElementById('water');
  const gl = cv.getContext('webgl', { antialias: false, alpha: false, powerPreference: 'low-power' });
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;   // slower water, no jump and no splash
  const sea = window.sea = { depth: 0, line: -1e4, splash: [0, 9, 0], ok: false, calm, titles: [], redraw() {} };
  if (!gl) return;
  const make = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
  const pr = gl.createProgram();
  gl.attachShader(pr, make(gl.VERTEX_SHADER, 'attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}'));
  gl.attachShader(pr, make(gl.FRAGMENT_SHADER, FRAG));
  gl.linkProgram(pr);
  if (!gl.getProgramParameter(pr, gl.LINK_STATUS)) { console.warn(gl.getProgramInfoLog(pr)); return; }
  gl.useProgram(pr);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0); gl.bindAttribLocation(pr, 0, 'a');
  gl.vertexAttribPointer(gl.getAttribLocation(pr, 'a'), 2, gl.FLOAT, false, 0, 0);
  const U = {}; for (const n of ['R', 'P', 'T', 'D', 'W', 'K', 'Q', 'S']) U[n] = gl.getUniformLocation(pr, n);
  sea.ok = true;
  document.documentElement.classList.add('gl');

  // A headline is drawn into a texture line by line, exactly where the page puts it.
  const PAD = 44;
  sea.addTitle = el => {
    const t = { el, tex: gl.createTexture(), off: [0, 0], size: [1, 1] };
    t.draw = () => {
      const box = el.getBoundingClientRect(), dpr = Math.min(devicePixelRatio || 1, 2);
      const c = document.createElement('canvas'), w = box.width + PAD * 2, h = box.height + PAD * 2;
      const k = Math.min(dpr, 4000 / w); c.width = w * k; c.height = h * k;
      const x = c.getContext('2d'), cs = getComputedStyle(el);
      x.scale(k, k); x.font = `${cs.fontWeight} ${cs.fontSize} Display`; x.textBaseline = 'alphabetic';
      for (const ln of el.children) {
        const r = ln.getBoundingClientRect(), s = ln.textContent.toUpperCase(), m = x.measureText(s);
        const asc = m.fontBoundingBoxAscent, desc = m.fontBoundingBoxDescent;
        x.fillText(s, r.left - box.left + PAD, r.top - box.top + PAD + (r.height - asc - desc) / 2 + asc);
      }
      gl.bindTexture(gl.TEXTURE_2D, t.tex);
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, c);
      for (const [a, b] of [[gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE], [gl.TEXTURE_MIN_FILTER, gl.LINEAR]]) gl.texParameteri(gl.TEXTURE_2D, a, b);
      t.size = [w, h];
    };
    sea.titles.push(t);
  };
  let quality = 1, slow = 0, last = 0, clock = 12;
  sea.draw = now => {
    const dt = Math.min((now - last) / 1000, .1); last = now;
    clock += dt * (calm ? .6 : 1); sea.splash[1] += dt;
    // Step the resolution down when the graphics card cannot keep up.
    slow = dt > .024 ? slow + 1 : Math.max(0, slow - 1);
    if (slow > 40 && quality > .45) { quality *= .75; slow = 0; }
    const w = innerWidth, h = cv.clientHeight, vis = sea.titles.find(t => { const r = t.el.getBoundingClientRect(); return r.bottom > -60 && r.top < h + 60; });
    const s = Math.max(.5, (vis ? Math.min(devicePixelRatio || 1, 2) : .7) * quality);
    const W = Math.round(w * s), H = Math.round(h * s);
    if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; gl.viewport(0, 0, W, H); }
    gl.uniform2f(U.R, W, H); gl.uniform1f(U.P, s); gl.uniform1f(U.T, clock);
    gl.uniform1f(U.D, sea.depth); gl.uniform1f(U.W, sea.line); gl.uniform3f(U.S, ...sea.splash);
    gl.uniform1f(U.K, vis ? 1 : 0);
    if (vis) { const r = vis.el.getBoundingClientRect(); gl.bindTexture(gl.TEXTURE_2D, vis.tex); gl.uniform4f(U.Q, r.left - PAD, r.top - PAD, vis.size[0], vis.size[1]); }
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
})();
