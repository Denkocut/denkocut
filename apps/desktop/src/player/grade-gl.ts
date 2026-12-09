// SPDX-License-Identifier: AGPL-3.0-only
// Draws one <video> or <img> into a WebGL2 canvas through the same .cube LUT
// the export applies with FFmpeg's lut3d, interpolated the same way
// (tetrahedral). The vignette matches the engine's mask exactly (lut.rs
// `vignette_at`); sharpening and grain approximate FFmpeg's unsharp and noise.
// Face exposure blends two LUTs by the engine's soft oval (lut.rs
// `face_weight`), as the export's maskedmerge does. The source's code values go
// in untouched (no colour conversion on upload), as FFmpeg feeds lut3d.
// It allocates nothing per frame.

import type { Cube } from "./cube";

/** In the FFmpeg settings the export uses (engine: lut.rs `spatial_json`). */
export interface Spatial {
  /** 0 to 100 each; null for none. */
  vignette: { amount: number; feather: number; roundness: number } | null;
  /** unsharp's luma amount (0 to 1.5). */
  sharpen: number;
  /** noise's luma strength (0 to 30 code values). */
  grain: number;
}

export const NO_SPATIAL: Spatial = { vignette: null, sharpen: 0, grain: 0 };

/** Fractions of the picture. */
export interface FaceBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

const VERTEX = `#version 300 es
out vec2 uv;
void main() {
  // One triangle that covers the canvas; uv runs top to bottom like the picture.
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  uv = vec2(p.x, 1.0 - p.y);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
precision highp sampler3D;
in vec2 uv;
out vec4 color;
uniform sampler2D src;
uniform sampler3D lut;
uniform bool useLut;
uniform sampler3D faceLut;
uniform bool useFace;
uniform vec4 face;
uniform vec3 domainMin;
uniform vec3 domainSpan;
uniform int lutSize;
uniform bool useDraft;
uniform vec3 gain;
uniform float contrast;
uniform float saturation;
uniform vec3 vignette;
uniform float sharpen;
uniform float grain;
uniform float seed;
uniform vec2 size;

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

vec3 at(sampler3D t, ivec3 i) {
  return texelFetch(t, i, 0).rgb;
}

// Tetrahedral interpolation, as FFmpeg's lut3d=interp=tetrahedral.
vec3 tetrahedral(sampler3D t, vec3 p) {
  float n = float(lutSize - 1);
  vec3 x = p * n;
  vec3 i0 = min(floor(x), vec3(n - 1.0));
  vec3 f = x - i0;
  ivec3 b = ivec3(i0);
  vec3 c000 = at(t, b);
  vec3 c111 = at(t, b + ivec3(1));
  if (f.r > f.g) {
    if (f.g > f.b) return c000 + f.r * (at(t, b + ivec3(1, 0, 0)) - c000) + f.g * (at(t, b + ivec3(1, 1, 0)) - at(t, b + ivec3(1, 0, 0))) + f.b * (c111 - at(t, b + ivec3(1, 1, 0)));
    if (f.r > f.b) return c000 + f.r * (at(t, b + ivec3(1, 0, 0)) - c000) + f.b * (at(t, b + ivec3(1, 0, 1)) - at(t, b + ivec3(1, 0, 0))) + f.g * (c111 - at(t, b + ivec3(1, 0, 1)));
    return c000 + f.b * (at(t, b + ivec3(0, 0, 1)) - c000) + f.r * (at(t, b + ivec3(1, 0, 1)) - at(t, b + ivec3(0, 0, 1))) + f.g * (c111 - at(t, b + ivec3(1, 0, 1)));
  }
  if (f.b > f.g) return c000 + f.b * (at(t, b + ivec3(0, 0, 1)) - c000) + f.g * (at(t, b + ivec3(0, 1, 1)) - at(t, b + ivec3(0, 0, 1))) + f.r * (c111 - at(t, b + ivec3(0, 1, 1)));
  if (f.b > f.r) return c000 + f.g * (at(t, b + ivec3(0, 1, 0)) - c000) + f.b * (at(t, b + ivec3(0, 1, 1)) - at(t, b + ivec3(0, 1, 0))) + f.r * (c111 - at(t, b + ivec3(0, 1, 1)));
  return c000 + f.g * (at(t, b + ivec3(0, 1, 0)) - c000) + f.r * (at(t, b + ivec3(1, 1, 0)) - at(t, b + ivec3(0, 1, 0))) + f.b * (c111 - at(t, b + ivec3(1, 1, 0)));
}

// The Rec. 709 OETF and its inverse (engine: colorspace.rs), odd below 0.
vec3 oetf(vec3 l) {
  vec3 a = abs(l);
  return sign(l) * mix(1.099 * pow(a, vec3(0.45)) - 0.099, 4.5 * a, vec3(lessThan(a, vec3(0.018))));
}
vec3 inverseOetf(vec3 v) {
  vec3 a = abs(v);
  return sign(v) * mix(pow((a + 0.099) / 1.099, vec3(1.0 / 0.45)), a / 4.5, vec3(lessThan(a, vec3(0.081))));
}

float hash(vec2 p) {
  return fract(sin(dot(p, vec2(12.9898, 78.233)) + seed) * 43758.5453);
}

// The engine's face mask (lut.rs face_weight): all of the face's LUT inside a
// soft oval over the face box, a little below its middle, easing out over
// about the face's size again.
float faceWeight(vec2 p) {
  vec2 centre = vec2(face.x + face.z * 0.5, face.y + face.w * 0.55);
  vec2 radius = max(vec2(face.z * 0.75, face.w * 0.8), vec2(1e-3));
  return 1.0 - smoothstep(0.75, 1.6, length((p - centre) / radius));
}

void main() {
  vec3 c = texture(src, uv).rgb;
  if (sharpen > 0.0) {
    // unsharp's 5×5 blur, roughly: four bilinear taps around the pixel.
    vec2 t = 0.75 / size;
    vec3 blur = (texture(src, uv + vec2(t.x, t.y)).rgb + texture(src, uv - vec2(t.x, t.y)).rgb
      + texture(src, uv + vec2(t.x, -t.y)).rgb + texture(src, uv - vec2(t.x, -t.y)).rgb) * 0.25;
    c = clamp(c + sharpen * (c - blur), 0.0, 1.0);
  }
  if (useLut) {
    vec3 p = clamp((c - domainMin) / domainSpan, 0.0, 1.0);
    c = tetrahedral(lut, p);
    // Both LUTs come from the engine at one size and domain.
    if (useFace) c = mix(c, tetrahedral(faceLut, p), faceWeight(uv));
  }
  if (useDraft) {
    // The engine's exposure and white balance, contrast and saturation (draft.ts).
    c = oetf(inverseOetf(c) * gain);
    c = 0.409 + (c - 0.409) * contrast;
    float y = dot(c, LUMA);
    c = y + (c - y) * saturation;
  }
  if (vignette.x > 0.0) {
    // The engine's mask (lut.rs vignette_at): the distance to the corner following the
    // frame's shape or round, then a smooth rise from where the darkening starts.
    vec2 p = uv * 2.0 - 1.0;
    float aspect = size.y / size.x;
    float frame = length(p) / sqrt(2.0);
    float circle = length(vec2(p.x, p.y * aspect)) / length(vec2(1.0, aspect));
    float dark = vignette.x * smoothstep(vignette.y, 1.0, mix(frame, circle, vignette.z));
    // Laid over as video-range black (Y 16, neutral chroma), which in RGB is a plain scale.
    c *= 1.0 - dark;
  }
  if (grain > 0.0) c += (hash(uv * size) - 0.5) * grain / 255.0;
  color = vec4(clamp(c, 0.0, 1.0), 1.0);
}`;

function compile(gl: WebGL2RenderingContext, type: number, source: string): WebGLShader {
  const shader = gl.createShader(type);
  if (!shader) throw new Error("WebGL couldn't create a shader.");
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) ?? "The shader didn't compile.");
  return shader;
}

const UNIFORMS = ["src", "lut", "useLut", "faceLut", "useFace", "face", "domainMin", "domainSpan", "lutSize", "useDraft", "gain", "contrast", "saturation", "vignette", "sharpen", "grain", "seed", "size"] as const;
type Uniforms = Record<(typeof UNIFORMS)[number], WebGLUniformLocation | null>;

export class GradeRenderer {
  readonly canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext;
  private u: Uniforms;
  private frame: WebGLTexture;
  private luts = new Map<string, { tex: WebGLTexture; cube: Cube }>();
  private lut: { tex: WebGLTexture; cube: Cube } | null = null;
  private faceLut: { tex: WebGLTexture; cube: Cube } | null = null;
  private face: FaceBox | null = null;
  private draft = new Float32Array(5);
  private useDraft = false;
  private spatial: Spatial = NO_SPATIAL;

  /** Throws when WebGL2 isn't available; the player then keeps the plain <video>. */
  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, stencil: false, premultipliedAlpha: false, preserveDrawingBuffer: false });
    if (!gl) throw new Error("WebGL2 isn't available.");
    this.gl = gl;
    const program = gl.createProgram();
    gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, VERTEX));
    gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, FRAGMENT));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? "The shader didn't link.");
    gl.useProgram(program);
    this.u = Object.fromEntries(UNIFORMS.map((n) => [n, gl.getUniformLocation(program, n)])) as Uniforms;
    gl.uniform1i(this.u.src, 0);
    gl.uniform1i(this.u.lut, 1);
    gl.uniform1i(this.u.faceLut, 2);
    // A VAO with no buffers: the vertex shader makes its own triangle.
    gl.bindVertexArray(gl.createVertexArray());
    this.frame = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.frame);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    // The code values as they are, with no colour conversion: what lut3d sees.
    gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
  }

  setLut(path: string | null, cube: Cube | null): void {
    this.lut = path && cube ? this.texture(path, cube) : null;
  }

  /** `face` in fractions of the picture. Returns whether anything changed. */
  setFace(lut: { path: string; cube: Cube } | null, face: FaceBox | null): boolean {
    const next = lut && face ? this.texture(lut.path, lut.cube) : null;
    const box = next ? face : null;
    const same = next === this.faceLut && JSON.stringify(box) === JSON.stringify(this.face);
    this.faceLut = next;
    this.face = box;
    return !same;
  }

  private texture(path: string, cube: Cube): { tex: WebGLTexture; cube: Cube } {
    const gl = this.gl;
    let entry = this.luts.get(path);
    if (!entry) {
      const tex = gl.createTexture();
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_3D, tex);
      // Read with texelFetch: the shader interpolates (tetrahedral), not the sampler.
      gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      // Full floats: the table's precision, and nothing needs filtering.
      gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGB32F, cube.size, cube.size, cube.size, 0, gl.RGB, gl.FLOAT, cube.data);
      gl.activeTexture(gl.TEXTURE0);
      entry = { tex, cube };
      this.luts.set(path, entry);
    }
    return entry;
  }

  /** draft.ts `correction`: three gains, contrast, saturation. */
  setDraft(m: Float32Array | null): void {
    this.useDraft = Boolean(m);
    if (m) this.draft.set(m.subarray(0, 5));
  }

  setSpatial(s: Spatial): void {
    this.spatial = s;
  }

  /** Grain moves every frame. */
  get animated(): boolean {
    return this.spatial.grain > 0;
  }

  /** Returns false when it has no picture yet. */
  draw(source: HTMLVideoElement | HTMLImageElement, seed: number): boolean {
    const gl = this.gl;
    const w = source instanceof HTMLVideoElement ? source.videoWidth : source.naturalWidth;
    const h = source instanceof HTMLVideoElement ? source.videoHeight : source.naturalHeight;
    if (!w || !h || (source instanceof HTMLVideoElement && source.readyState < 2)) return false;
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.frame);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
    const u = this.u;
    const lut = this.lut;
    gl.uniform1i(u.useLut, lut ? 1 : 0);
    if (lut) {
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_3D, lut.tex);
      const { domainMin: lo, domainMax: hi, size } = lut.cube;
      gl.uniform3f(u.domainMin, lo[0], lo[1], lo[2]);
      gl.uniform3f(u.domainSpan, hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
      gl.uniform1i(u.lutSize, size);
    }
    const face = this.face;
    const faceLut = lut && face && this.faceLut?.cube.size === lut.cube.size ? this.faceLut : null;
    gl.uniform1i(u.useFace, faceLut ? 1 : 0);
    if (faceLut && face) {
      gl.activeTexture(gl.TEXTURE2);
      gl.bindTexture(gl.TEXTURE_3D, faceLut.tex);
      gl.uniform4f(u.face, face.x, face.y, face.w, face.h);
    }
    const d = this.draft;
    gl.uniform1i(u.useDraft, this.useDraft ? 1 : 0);
    if (this.useDraft) {
      gl.uniform3f(u.gain, d[0]!, d[1]!, d[2]!);
      gl.uniform1f(u.contrast, d[3]!);
      gl.uniform1f(u.saturation, d[4]!);
    }
    const s = this.spatial;
    const v = s.vignette;
    gl.uniform3f(u.vignette, v ? v.amount / 100 : 0, v ? 0.8 - (0.8 * v.feather) / 100 : 0, v ? v.roundness / 100 : 0);
    gl.uniform1f(u.sharpen, s.sharpen);
    gl.uniform1f(u.grain, s.grain);
    gl.uniform1f(u.seed, seed % 1000);
    gl.uniform2f(u.size, w, h);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    return true;
  }

  /** Bottom row first; call right after draw. */
  readPixels(): Uint8Array {
    const gl = this.gl;
    const out = new Uint8Array(this.canvas.width * this.canvas.height * 4);
    gl.readPixels(0, 0, this.canvas.width, this.canvas.height, gl.RGBA, gl.UNSIGNED_BYTE, out);
    return out;
  }

  /** Frees the GPU memory now rather than when the canvas is collected. */
  dispose(): void {
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
    this.luts.clear();
  }
}
