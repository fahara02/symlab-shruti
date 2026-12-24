/**
 * Every third-party file this page fetches at run time, pinned by revision and checked by SHA-256 before use.
 * Nothing here is hosted by this site: each file comes from its publisher. The same rows stand in docs/models.md.
 */

/** The sherpa-onnx WebAssembly build, as its publisher (k2-fsa) serves it in a Hugging Face space. */
const RUNTIME_BASE =
  "https://huggingface.co/spaces/k2-fsa/web-assembly-vad-asr-sherpa-onnx-zh-zipformer-ctc/resolve/" +
  "9d5fc71d88ab1222ed1af2274fb194592af48455/";

const ZIPFORMER_BASE =
  "https://huggingface.co/csukuangfj/sherpa-onnx-zipformer-small-en-2023-06-26/resolve/" +
  "e8add5377a6cb7b629b5a0e08d6afe7a73442814/";

/** Only its test recording is used: the model itself is far too large for a page. */
const PARAKEET_BASE =
  "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/" +
  "c71fb9dd741f3f98f5149db796c59affd29341f3/";

const MOONSHINE_BASE =
  "https://huggingface.co/csukuangfj/sherpa-onnx-moonshine-tiny-en-int8/resolve/" +
  "bf2b762c076d8ea61e2af0b3851c9564fb77552e/";

/** The runtime: the emscripten glue, the WebAssembly binary and sherpa-onnx's JavaScript API. */
export const runtime = {
  glue: {
    url: `${RUNTIME_BASE}sherpa-onnx-wasm-main-vad-asr.js`,
    sha256: "8a7f50a3e4e5930749e8aff9ad98f03753b87490e7796c576947611439dae9d0",
    size: 95_308,
  },
  wasm: {
    url: `${RUNTIME_BASE}sherpa-onnx-wasm-main-vad-asr.wasm`,
    sha256: "e4dead1d159c531282e635069fa9e028175dee71f3f90908186994655425b3ce",
    size: 11_722_172,
  },
  api: {
    url: `${RUNTIME_BASE}sherpa-onnx-asr.js`,
    sha256: "6297ed7520e0b4569486cd89be89045146728605418254fec4172194abc36c8d",
    size: 47_391,
  },
};

/**
 * The models. `files` maps the name used inside the runtime's memory file system to the pinned file.
 * Zipformer small is the first recogniser; Moonshine tiny is an optional second, larger download.
 */
export const models = {
  zipformer: {
    title: "Zipformer small (English)",
    licence: "Apache-2.0",
    kind: "transducer",
    files: {
      "encoder.onnx": {
        url: `${ZIPFORMER_BASE}encoder-epoch-99-avg-1.int8.onnx`,
        sha256: "3a6ac78a31cc2c60ca8c1e2e2f43c878fbbcaf051ada4900e0a42ef8ba53d375",
        size: 26_015_366,
      },
      "decoder.onnx": {
        url: `${ZIPFORMER_BASE}decoder-epoch-99-avg-1.int8.onnx`,
        sha256: "f462ab9189ba6f9b2658774e6bf3d651913de54a3833655dc5e093e2f5e4c2b6",
        size: 1_307_236,
      },
      "joiner.onnx": {
        url: `${ZIPFORMER_BASE}joiner-epoch-99-avg-1.int8.onnx`,
        sha256: "6b183b6ec656e4d3ca6b86d0aeca992dac14df80aae6b416d7c068d0ff2bd4d7",
        size: 259_335,
      },
      "tokens.txt": {
        url: `${ZIPFORMER_BASE}tokens.txt`,
        sha256: "49e3c2646595fd907228b3c6787069658f67b17377c60aeb8619c4551b2316fb",
        size: 5_048,
      },
    },
  },
  moonshine: {
    title: "Moonshine tiny (English)",
    licence: "MIT",
    kind: "moonshine",
    files: {
      "preprocess.onnx": {
        url: `${MOONSHINE_BASE}preprocess.onnx`,
        sha256: "f33addce61a143460fe753b5ee5b7db255e5140b5b779c065b94f6c83ff0bf4e",
        size: 6_800_738,
      },
      "encode.onnx": {
        url: `${MOONSHINE_BASE}encode.int8.onnx`,
        sha256: "8774dfba578de027ec6595c2c654a0836434489bc963a0db124a7f181f571acb",
        size: 18_249_187,
      },
      "uncached_decode.onnx": {
        url: `${MOONSHINE_BASE}uncached_decode.int8.onnx`,
        sha256: "216737000dd5881a17aa043f6bbd286add33e4c3b0ae257153e2ec15438bdc41",
        size: 53_216_096,
      },
      "cached_decode.onnx": {
        url: `${MOONSHINE_BASE}cached_decode.int8.onnx`,
        sha256: "2aff28bba6a03d8dcf5c9feac45462629bae37317442299f28115ad09da773f6",
        size: 45_264_830,
      },
      "tokens.txt": {
        url: `${MOONSHINE_BASE}tokens.txt`,
        sha256: "1165c2aeb9f72f457a83be2d459a09054f27490acd9b41bd43794dfd25e296ea",
        size: 436_688,
      },
    },
  },
};

/**
 * Prepared clips for the page without a microphone: test recordings that sherpa-onnx ships with its models, read
 * from LibriSpeech (CC BY 4.0). They are played through the same capture path as a microphone.
 */
export const clips = [
  {
    id: "portrait",
    title: "Clip 1, 7.4 s",
    said: "well, I don't wish to see it any more …",
    url: `${PARAKEET_BASE}test_wavs/0.wav`,
    sha256: "5fceacff0315d49cb59fcc505bcecf1ed5f2f35c2897b1e65a59f30e5d922150",
    size: 237_964,
  },
  {
    id: "thoughts",
    title: "Clip 2, 4.8 s",
    said: "yet these thoughts affected Hester Prynne less with hope than apprehension",
    url: `${ZIPFORMER_BASE}test_wavs/8k.wav`,
    sha256: "f6f3c8b33e2534cdc154fe773ad2750f1f6a2ca5096179cdf037ae782456613e",
    size: 77_244,
  },
];
