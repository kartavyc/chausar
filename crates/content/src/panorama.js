// Shared by the editor and the standalone page. No dependencies or dynamic scripts.
// Angles are degrees. Pitch is positive above the horizon. FOV is vertical.
const rad = Math.PI / 180;
const limit = (x, min, max) => Math.min(max, Math.max(min, x));
const home = { yaw: 0, pitch: 0, fov: 75 };

export function projectSpot(spot, camera, aspect) {
  const delta = (spot.yaw - camera.yaw) * rad;
  const pitch = spot.pitch * rad;
  const angle = camera.pitch * rad;
  const straight = Math.cos(pitch) * Math.cos(delta);
  const depth = Math.cos(angle) * straight + Math.sin(angle) * Math.sin(pitch);
  if (depth <= 0) return null;
  const scale = depth * Math.tan((camera.fov * rad) / 2);
  const x = (Math.cos(pitch) * Math.sin(delta)) / (scale * aspect);
  const y =
    (Math.cos(angle) * Math.sin(pitch) - Math.sin(angle) * straight) / scale;
  return Math.max(Math.abs(x), Math.abs(y)) <= 1
    ? [50 + x * 50, 50 - y * 50]
    : null;
}

// WebGL is optional. On constrained devices, a small canvas can trace the same
// viewing rays through the sphere. Wrap at the seam and clamp at the poles.
function software(canvas, image) {
  const source = document.createElement("canvas");
  const w = (source.width = Math.min(2048, image.naturalWidth));
  const h = (source.height = Math.min(1024, image.naturalHeight));
  const copy = source.getContext("2d");
  copy.drawImage(image, 0, 0, w, h);
  const pixels = copy.getImageData(0, 0, w, h).data;
  const ctx = canvas.getContext("2d");
  return (yaw, pitch, f, aspect) => {
    const { width, height } = canvas;
    const frame = ctx.createImageData(width, height);
    const cos = Math.cos(pitch),
      sin = Math.sin(pitch);
    let n = 0;
    for (let j = 0; j < height; j++) {
      const y = (1 - ((j + 0.5) * 2) / height) * f;
      const z = cos - sin * y;
      const up = sin + cos * y;
      for (let i = 0; i < width; i++) {
        const x = (((i + 0.5) * 2) / width - 1) * aspect * f;
        const u = 0.5 + (yaw + Math.atan2(x, z)) / (2 * Math.PI);
        const v = 0.5 - Math.atan2(up, Math.sqrt(x * x + z * z)) / Math.PI;
        // Bilinear filtering matches the texture sampler and softens fine lines while turning.
        const col = (u - Math.floor(u)) * w - 0.5;
        const row = limit(v * h - 0.5, 0, h - 1);
        const left = Math.floor(col),
          top = Math.floor(row);
        const dx = col - left,
          dy = row - top;
        const a = 4 * (top * w + (left < 0 ? w - 1 : left));
        const b = 4 * (top * w + (left + 1 === w ? 0 : left + 1));
        const down = top + 1 === h ? 0 : w * 4;
        for (let k = 0; k < 4; k++) {
          const above = pixels[a + k] * (1 - dx) + pixels[b + k] * dx;
          const below =
            pixels[a + down + k] * (1 - dx) + pixels[b + down + k] * dx;
          frame.data[n++] = above * (1 - dy) + below * dy;
        }
      }
    }
    ctx.putImageData(frame, 0, 0);
  };
}

function accelerated(gl, image, dispose) {
  const program = gl.createProgram();
  const buffer = gl.createBuffer(),
    texture = gl.createTexture();
  dispose.push(() => {
    gl.deleteTexture(texture);
    gl.deleteBuffer(buffer);
    gl.useProgram(null);
    gl.deleteProgram(program);
  });
  function attach(type, code) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, code);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  attach(
    gl.VERTEX_SHADER,
    "attribute vec2 p; varying vec2 v; void main(){v=p; gl_Position=vec4(p,0.,1.);}",
  );
  attach(
    gl.FRAGMENT_SHADER,
    "precision highp float; varying vec2 v; uniform sampler2D t; uniform float yaw,pitch,f,aspect;" +
      "void main(){ float x=v.x*aspect*f, y=v.y*f;" +
      "float c=cos(pitch), s=sin(pitch), z=c-s*y, up=s+c*y;" +
      "float u=fract(.5+(yaw+atan(x,z))/6.2831853);" +
      "float w=.5-atan(up,length(vec2(x,z)))/3.1415927;" +
      "gl_FragColor=texture2D(t,vec2(u,w)); }",
  );
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  gl.bufferData(
    gl.ARRAY_BUFFER,
    new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
    gl.STATIC_DRAW,
  );
  const p = gl.getAttribLocation(program, "p");
  gl.enableVertexAttribArray(p);
  gl.vertexAttribPointer(p, 2, gl.FLOAT, false, 0, 0);
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
  if (gl.getError() !== gl.NO_ERROR) return null;
  return (yaw, pitch, f, aspect) => {
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    for (const [name, value] of Object.entries({ yaw, pitch, f, aspect }))
      gl.uniform1f(gl.getUniformLocation(program, name), value);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  };
}

// The host owns only the canvas. Its parent supplies the focusable stage, labels and spots.
export function panorama(
  host,
  image,
  { tile = false, initial = home, onMove } = {},
) {
  let canvas = document.createElement("canvas");
  let view = { ...home, yaw: initial.yaw, pitch: initial.pitch };
  let frame = 0,
    drag = null,
    gl = null,
    paint = null;
  const dispose = [];
  let closed = false;
  function draw() {
    if (closed) return;
    const { clientWidth: w, clientHeight: h } = host;
    if (!w || !h) return;
    const scale = Math.min(
      devicePixelRatio,
      2,
      (gl ? 4096 : tile ? 400 : 860) / w,
    );
    const width = Math.max(1, Math.round(w * scale)),
      height = Math.max(1, Math.round(h * scale));
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    paint(
      view.yaw * rad,
      view.pitch * rad,
      Math.tan((view.fov * rad) / 2),
      w / h,
    );
    onMove?.(view, w / h);
  }
  function schedule() {
    if (closed) return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(draw);
  }
  function release() {
    canvas.removeEventListener("webglcontextlost", fallback);
    if (gl && !gl.isContextLost()) {
      for (const clear of dispose) clear();
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    }
    dispose.length = 0;
    gl = null;
  }
  function mount() {
    canvas.style.cssText = "width:100%;height:100%;display:block";
    host.replaceChildren(canvas);
    draw();
  }
  function fallback() {
    if (closed) return;
    release();
    canvas = document.createElement("canvas");
    paint = software(canvas, image);
    mount();
  }
  if (!tile) {
    try {
      gl = canvas.getContext("webgl", { antialias: false });
      if (gl) paint = accelerated(gl, image, dispose);
    } catch {
      /* A device can reject textures larger than its limit. */
    }
  }
  if (paint) {
    canvas.addEventListener("webglcontextlost", fallback);
    mount();
  } else fallback();
  const resize = new ResizeObserver(schedule);
  resize.observe(host);
  function move(yaw, pitch, fov = view.fov) {
    view = {
      yaw: (((yaw % 360) + 540) % 360) - 180,
      pitch: limit(pitch, -90, 90),
      fov: limit(fov, 35, 100),
    };
    schedule();
  }
  function command(key) {
    const { yaw, pitch, fov } = view;
    switch (key) {
      case "ArrowLeft":
        move(yaw - 6, pitch);
        break;
      case "ArrowRight":
        move(yaw + 6, pitch);
        break;
      case "ArrowUp":
        move(yaw, pitch + 6);
        break;
      case "ArrowDown":
        move(yaw, pitch - 6);
        break;
      case "=":
      case "+":
        move(yaw, pitch, fov - 5);
        break;
      case "-":
        move(yaw, pitch, fov + 5);
        break;
      case "Home":
        move(0, 0, home.fov);
        break;
      default:
        return false;
    }
    return true;
  }
  const events = new AbortController();
  if (!tile) {
    const options = { signal: events.signal };
    host.addEventListener(
      "pointerdown",
      (e) => {
        if (e.button !== 0 || drag) return;
        host.parentElement.focus({ preventScroll: true });
        drag = { id: e.pointerId, x: e.clientX, y: e.clientY, ...view };
        host.setPointerCapture(e.pointerId);
      },
      options,
    );
    host.addEventListener(
      "pointermove",
      (e) => {
        if (drag?.id !== e.pointerId) return;
        const step = view.fov / host.clientHeight;
        move(
          drag.yaw - (e.clientX - drag.x) * step,
          drag.pitch + (e.clientY - drag.y) * step,
        );
      },
      options,
    );
    const stop = (e) => {
      if (e.pointerId === drag?.id) drag = null;
    };
    for (const event of ["pointerup", "pointercancel", "lostpointercapture"])
      host.addEventListener(event, stop, options);
    host.addEventListener(
      "wheel",
      (e) => {
        if (e.ctrlKey || e.metaKey) return;
        e.preventDefault();
        move(view.yaw, view.pitch, view.fov + e.deltaY * 0.05);
      },
      { ...options, passive: false },
    );
  }
  return {
    command,
    face: (spot) => move(spot.yaw, spot.pitch, home.fov),
    destroy() {
      closed = true;
      events.abort();
      resize.disconnect();
      cancelAnimationFrame(frame);
      release();
      canvas.remove();
    },
  };
}
