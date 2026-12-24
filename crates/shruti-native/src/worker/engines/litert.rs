//! The edge to LiteRT (TensorFlow Lite): its C API, loaded when the worker starts from the
//! official prebuilt library (`libLiteRt.so` of Google's `ai-edge-litert` release), and one
//! owner of everything made through it, freed in the right order. The functions and the layout
//! of the one struct passed by value are those of the C headers of LiteRT 2.5.0
//! (`litert/c/litert_*.h`).
//!
//! This is the only file of the crate with `unsafe` (deviation DEV-004): every call into
//! the library, each block with its reason. The handles never leave this file and are used by one
//! thread, the worker's. A fault inside the library still ends the worker process, and the host
//! answers the job `Crashed` and starts a new worker.
// DEV-004: calls into the LiteRT C library need `unsafe`; each block says why it holds.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr;

use libloading::Library;

use crate::protocol::JobFailure;
use crate::worker::engines::LoadError;

/// A LiteRT object, owned by the C library.
type Handle = *mut c_void;

/// `LiteRtStatus`, a C enum: kept as a number, never as a Rust enum.
type Status = c_int;

/// `kLiteRtStatusOk`.
const STATUS_OK: Status = 0;

/// `kLiteRtHwAcceleratorCpu`.
const ACCELERATOR_CPU: c_int = 1;

/// `kLiteRtTensorBufferTypeHostMemory`.
const BUFFER_HOST_MEMORY: c_int = 1;

/// `kLiteRtTensorBufferLockModeRead`.
const LOCK_READ: c_int = 0;

/// `kLiteRtTensorBufferLockModeWrite`.
const LOCK_WRITE: c_int = 1;

/// `kLiteRtElementTypeFloat32`.
pub(crate) const ELEMENT_FLOAT32: i32 = 1;

/// `kLiteRtElementTypeInt32`.
pub(crate) const ELEMENT_INT32: i32 = 2;

/// Bytes of one element of the two types taken here.
const ELEMENT_BYTES: usize = 4;

/// `LITERT_TENSOR_MAX_RANK`.
const RANK_MAX: usize = 8;

/// The bits of the rank in the first word of `LiteRtLayout` (`unsigned int rank : 7`, the first
/// bit field, which GCC and Clang put in the lowest bits on little-endian systems).
const RANK_BITS: c_uint = 0x7F;

/// The bit after the rank: `bool has_strides : 1`. A strided tensor is not dense, so its bytes
/// are not the plain row-major copy this file reads and writes; such a model is refused.
const STRIDES_BIT: c_uint = 0x80;

/// The name LiteRT 2.5.0 gives the options of its CPU accelerator (`LrtGetCpuOptionsIdentifier`).
const CPU_OPTIONS_NAME: &CStr = c"xnnpack";

/// The most signatures, inputs or outputs a model may have: far more than a speech model has. A
/// model with more is refused at load, never read in part.
const COUNT_MAX: usize = 64;

/// `LiteRtLayout`: 68 bytes, as the header's static assertions say.
#[repr(C)]
#[derive(Clone, Copy)]
struct Layout {
    rank_and_flags: c_uint,
    dimensions: [i32; RANK_MAX],
    strides: [u32; RANK_MAX],
}

/// `LiteRtRankedTensorType`: 72 bytes, the layout at offset 4.
#[repr(C)]
#[derive(Clone, Copy)]
struct RankedTensorType {
    element_type: c_int,
    layout: Layout,
}

const _: () = assert!(size_of::<Layout>() == 68 && size_of::<RankedTensorType>() == 72);

/// The functions of the C API this engine calls.
struct Api {
    create_environment: unsafe extern "C" fn(c_int, *const c_void, *mut Handle) -> Status,
    destroy_environment: unsafe extern "C" fn(Handle),
    create_model: unsafe extern "C" fn(Handle, *const c_char, *mut Handle) -> Status,
    destroy_model: unsafe extern "C" fn(Handle),
    count_signatures: unsafe extern "C" fn(Handle, *mut usize) -> Status,
    signature: unsafe extern "C" fn(Handle, usize, *mut Handle) -> Status,
    signature_key: unsafe extern "C" fn(Handle, *mut *const c_char) -> Status,
    count_inputs: unsafe extern "C" fn(Handle, *mut usize) -> Status,
    count_outputs: unsafe extern "C" fn(Handle, *mut usize) -> Status,
    input_tensor: unsafe extern "C" fn(Handle, usize, *mut Handle) -> Status,
    output_tensor: unsafe extern "C" fn(Handle, usize, *mut Handle) -> Status,
    ranked_type: unsafe extern "C" fn(Handle, *mut RankedTensorType) -> Status,
    create_options: unsafe extern "C" fn(*mut Handle) -> Status,
    destroy_options: unsafe extern "C" fn(Handle),
    set_accelerators: unsafe extern "C" fn(Handle, c_int) -> Status,
    create_opaque: unsafe extern "C" fn(*const c_char, *mut c_void, Deleter, *mut Handle) -> Status,
    destroy_opaque: unsafe extern "C" fn(Handle),
    add_opaque: unsafe extern "C" fn(Handle, Handle) -> Status,
    create_compiled: unsafe extern "C" fn(Handle, Handle, Handle, *mut Handle) -> Status,
    destroy_compiled: unsafe extern "C" fn(Handle),
    create_buffer:
        unsafe extern "C" fn(Handle, c_int, *const RankedTensorType, usize, *mut Handle) -> Status,
    destroy_buffer: unsafe extern "C" fn(Handle),
    lock_buffer: unsafe extern "C" fn(Handle, *mut *mut c_void, c_int) -> Status,
    unlock_buffer: unsafe extern "C" fn(Handle) -> Status,
    run: unsafe extern "C" fn(Handle, usize, usize, *mut Handle, usize, *mut Handle) -> Status,
    /// Kept loaded while any function above may be called; dropped last.
    _library: Library,
}

/// The destructor LiteRT calls on an options payload.
type Deleter = Option<extern "C" fn(*mut c_void)>;

/// One tensor of a signature and the buffer made for it.
pub(crate) struct Tensor {
    /// Its element type (`ELEMENT_FLOAT32` or `ELEMENT_INT32`).
    pub element_type: i32,
    /// Its shape.
    pub shape: Vec<usize>,
    bytes: usize,
    buffer: Handle,
}

#[cfg(test)]
impl Tensor {
    /// A tensor with no buffer, for tests of the checks made on signatures.
    pub(crate) fn without_buffer(element_type: i32, shape: &[usize]) -> Tensor {
        Tensor {
            element_type,
            shape: shape.to_vec(),
            bytes: 0,
            buffer: ptr::null_mut(),
        }
    }
}

/// One signature of the model, with its tensors in the model's order.
pub(crate) struct Signature {
    /// Its key, such as `encode`.
    pub key: String,
    /// Its inputs.
    pub inputs: Vec<Tensor>,
    /// Its outputs.
    pub outputs: Vec<Tensor>,
}

/// Where a tensor is: signature, input or output, and its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The signature's number.
    pub signature: usize,
    /// True for an input.
    pub input: bool,
    /// The tensor's number among its signature's inputs or outputs.
    pub index: usize,
}

/// A model compiled for the CPU, with a buffer for every tensor of every signature.
pub(crate) struct Runtime {
    environment: Handle,
    model: Handle,
    options: Handle,
    compiled: Handle,
    signatures: Vec<Signature>,
    /// The CPU options' text: LiteRT reads it while the options live.
    cpu_settings: CString,
    /// Dropped after `Drop::drop` has freed everything above.
    api: Api,
}

impl Runtime {
    /// Loads the library, then the model, compiled for the CPU with `threads` threads.
    pub fn load(library: &str, model: &str, threads: u32) -> Result<Runtime, LoadError> {
        // SAFETY: loading a library runs its initialisers. The path is the LiteRT library the
        // host named (`--library`); its initialisers are LiteRT's own.
        let library = unsafe { Library::new(library) }.map_err(|_| refused("LiteRT library"))?;
        let api = load_api(library)?;
        let settings = format!("num_threads = {threads}\n");
        let mut runtime = Runtime {
            environment: ptr::null_mut(),
            model: ptr::null_mut(),
            options: ptr::null_mut(),
            compiled: ptr::null_mut(),
            signatures: Vec::new(),
            cpu_settings: CString::new(settings).map_err(|_| refused("thread count"))?,
            api,
        };
        runtime.open(model)?;
        runtime.compile()?;
        runtime.read_signatures()?;
        Ok(runtime)
    }

    /// The signatures, in the model's order.
    pub fn signatures(&self) -> &[Signature] {
        &self.signatures
    }

    /// Writes a tensor's bytes; `bytes` must be exactly its size.
    pub fn write(&mut self, place: Place, bytes: &[u8]) -> Result<(), JobFailure> {
        let tensor = self.tensor(place)?;
        if bytes.len() != tensor.bytes {
            return Err(JobFailure::Error);
        }
        let memory = self.lock(tensor.buffer, LOCK_WRITE)?;
        // SAFETY: `memory` is the buffer's host memory, locked for writing, at least
        // `tensor.bytes` long (the buffer was made with that size); `bytes` is ours and does
        // not overlap it.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), memory.cast::<u8>(), bytes.len()) };
        self.unlock(tensor.buffer)
    }

    /// Reads a tensor's bytes through `read`.
    pub fn read<T>(&self, place: Place, read: impl FnOnce(&[u8]) -> T) -> Result<T, JobFailure> {
        let tensor = self.tensor(place)?;
        let memory = self.lock(tensor.buffer, LOCK_READ)?;
        // SAFETY: `memory` is the buffer's host memory, locked for reading, at least
        // `tensor.bytes` long; nothing writes it until it is unlocked below, and the slice does
        // not outlive this call.
        let found = read(unsafe { std::slice::from_raw_parts(memory.cast::<u8>(), tensor.bytes) });
        self.unlock(tensor.buffer)?;
        Ok(found)
    }

    /// Runs a signature on its input buffers into its output buffers.
    pub fn run(&mut self, signature: usize) -> Result<(), JobFailure> {
        let found = self.signatures.get(signature).ok_or(JobFailure::Error)?;
        let mut inputs: Vec<Handle> = found.inputs.iter().map(|tensor| tensor.buffer).collect();
        let mut outputs: Vec<Handle> = found.outputs.iter().map(|tensor| tensor.buffer).collect();
        // SAFETY: the compiled model and every buffer are live; the two arrays hold one buffer
        // per input and output of this signature, in its order, with the sizes LiteRT gave.
        let status = unsafe {
            (self.api.run)(
                self.compiled,
                signature,
                inputs.len(),
                inputs.as_mut_ptr(),
                outputs.len(),
                outputs.as_mut_ptr(),
            )
        };
        ok(status).map_err(|()| JobFailure::Error)
    }

    /// The environment and the model.
    fn open(&mut self, model: &str) -> Result<(), LoadError> {
        let path = CString::new(model).map_err(|_| refused("model path"))?;
        // SAFETY: no options are passed (count 0, null); the out pointer is a field of ours.
        let status =
            unsafe { (self.api.create_environment)(0, ptr::null(), &mut self.environment) };
        ok(status).map_err(|()| refused("LiteRT environment"))?;
        // SAFETY: the environment is live and `path` is a NUL-terminated string that outlives
        // the call; the out pointer is a field of ours.
        let status =
            unsafe { (self.api.create_model)(self.environment, path.as_ptr(), &mut self.model) };
        ok(status).map_err(|()| refused("model"))
    }

    /// Options for the CPU with its thread count, and the compiled model.
    fn compile(&mut self) -> Result<(), LoadError> {
        // SAFETY: the out pointer is a field of ours.
        let status = unsafe { (self.api.create_options)(&mut self.options) };
        ok(status).map_err(|()| refused("options"))?;
        // SAFETY: the options are live.
        let status = unsafe { (self.api.set_accelerators)(self.options, ACCELERATOR_CPU) };
        ok(status).map_err(|()| refused("CPU accelerator"))?;
        let mut cpu: Handle = ptr::null_mut();
        let payload = self.cpu_settings.as_ptr().cast_mut().cast::<c_void>();
        // SAFETY: the name is a static NUL-terminated string; the payload is our CString, which
        // lives as long as the options (a field of this struct, dropped after them); the deleter
        // frees nothing for that reason.
        let status = unsafe {
            (self.api.create_opaque)(CPU_OPTIONS_NAME.as_ptr(), payload, Some(keep), &mut cpu)
        };
        ok(status).map_err(|()| refused("CPU options"))?;
        // SAFETY: both are live; on success the options take ownership of `cpu`
        // (litert_options.h), on failure it stays ours.
        let status = unsafe { (self.api.add_opaque)(self.options, cpu) };
        if ok(status).is_err() {
            // SAFETY: `cpu` was made above, was not taken by the options, and is not used again;
            // its deleter frees nothing (the payload is our CString).
            unsafe { (self.api.destroy_opaque)(cpu) };
            return Err(refused("CPU options"));
        }
        // SAFETY: environment, model and options are live; the options stay alive and unshared
        // as the header asks; the out pointer is a field of ours.
        let status = unsafe {
            (self.api.create_compiled)(
                self.environment,
                self.model,
                self.options,
                &mut self.compiled,
            )
        };
        ok(status).map_err(|()| refused("compiled model"))
    }

    /// Every signature of the model, with a buffer for each of its tensors. Each signature is
    /// kept as soon as it is read, so `Drop` frees its buffers when a later step fails.
    fn read_signatures(&mut self) -> Result<(), LoadError> {
        let mut count = 0_usize;
        // SAFETY: the model is live; the out pointer is a local.
        ok(unsafe { (self.api.count_signatures)(self.model, &mut count) })
            .map_err(|()| refused("signatures"))?;
        let count = within_count(count).ok_or(refused("signatures"))?;
        for index in 0..count {
            let mut signature: Handle = ptr::null_mut();
            // SAFETY: the model is live and `index` is below its count; out pointer local.
            ok(unsafe { (self.api.signature)(self.model, index, &mut signature) })
                .map_err(|()| refused("signature"))?;
            let key = self.signature_key(signature)?;
            self.signatures.push(Signature {
                key,
                inputs: Vec::new(),
                outputs: Vec::new(),
            });
            let inputs = self.read_tensors(signature, true)?;
            let kept = self.signatures.last_mut().ok_or(refused("signature"))?;
            kept.inputs = inputs;
            let outputs = self.read_tensors(signature, false)?;
            let kept = self.signatures.last_mut().ok_or(refused("signature"))?;
            kept.outputs = outputs;
        }
        Ok(())
    }

    /// A signature's key.
    fn signature_key(&self, signature: Handle) -> Result<String, LoadError> {
        let mut key: *const c_char = ptr::null();
        // SAFETY: the signature belongs to the live model; out pointer local.
        ok(unsafe { (self.api.signature_key)(signature, &mut key) })
            .map_err(|()| refused("signature key"))?;
        if key.is_null() {
            return Err(refused("signature key"));
        }
        // SAFETY: LiteRT returned a NUL-terminated string owned by the live model; it is copied
        // at once.
        Ok(unsafe { CStr::from_ptr(key) }
            .to_string_lossy()
            .into_owned())
    }

    /// The inputs or outputs of a signature, each with a host-memory buffer of its size; when
    /// one fails, the buffers already made are freed.
    fn read_tensors(&self, signature: Handle, input: bool) -> Result<Vec<Tensor>, LoadError> {
        let (counter, getter) = if input {
            (self.api.count_inputs, self.api.input_tensor)
        } else {
            (self.api.count_outputs, self.api.output_tensor)
        };
        let mut count = 0_usize;
        // SAFETY: the signature belongs to the live model; out pointer local.
        ok(unsafe { counter(signature, &mut count) }).map_err(|()| refused("tensors"))?;
        let count = within_count(count).ok_or(refused("tensors"))?;
        let mut found = Vec::new();
        for index in 0..count {
            let mut tensor: Handle = ptr::null_mut();
            // SAFETY: `index` is below the signature's count; out pointer local.
            ok(unsafe { getter(signature, index, &mut tensor) }).map_err(|()| refused("tensor"))?;
            match self.buffer_for(tensor) {
                Ok(made) => found.push(made),
                Err(error) => {
                    self.free_tensors(&found);
                    return Err(error);
                }
            }
        }
        Ok(found)
    }

    /// A host-memory buffer for one tensor of the model. Only dense 32-bit floats and integers of
    /// a fixed shape are taken.
    fn buffer_for(&self, tensor: Handle) -> Result<Tensor, LoadError> {
        let mut kind = RankedTensorType {
            element_type: 0,
            layout: Layout {
                rank_and_flags: 0,
                dimensions: [0; RANK_MAX],
                strides: [0; RANK_MAX],
            },
        };
        // SAFETY: the tensor belongs to the live model; `kind` is a local of the size and layout
        // the header asserts (72 bytes).
        ok(unsafe { (self.api.ranked_type)(tensor, &mut kind) })
            .map_err(|()| refused("tensor type"))?;
        let (shape, bytes) = shape_of(&kind).ok_or(refused("tensor shape"))?;
        let mut buffer: Handle = ptr::null_mut();
        // SAFETY: the environment is live; `kind` is the tensor's own type as LiteRT gave it;
        // `bytes` is the size of that shape; out pointer local.
        let status = unsafe {
            (self.api.create_buffer)(
                self.environment,
                BUFFER_HOST_MEMORY,
                &kind,
                bytes,
                &mut buffer,
            )
        };
        ok(status).map_err(|()| refused("tensor buffer"))?;
        Ok(Tensor {
            element_type: kind.element_type,
            shape,
            bytes,
            buffer,
        })
    }

    /// The tensor at a place.
    fn tensor(&self, place: Place) -> Result<&Tensor, JobFailure> {
        let signature = self
            .signatures
            .get(place.signature)
            .ok_or(JobFailure::Error)?;
        let tensors = if place.input {
            &signature.inputs
        } else {
            &signature.outputs
        };
        tensors.get(place.index).ok_or(JobFailure::Error)
    }

    /// Locks a buffer; its host memory, never null.
    fn lock(&self, buffer: Handle, mode: c_int) -> Result<*mut c_void, JobFailure> {
        let mut memory: *mut c_void = ptr::null_mut();
        // SAFETY: the buffer is live and not locked (every lock here is undone before the
        // method that took it returns); out pointer local.
        ok(unsafe { (self.api.lock_buffer)(buffer, &mut memory, mode) })
            .map_err(|()| JobFailure::Error)?;
        if memory.is_null() {
            return Err(JobFailure::Error);
        }
        Ok(memory)
    }

    /// Unlocks a buffer locked by [`Runtime::lock`].
    fn unlock(&self, buffer: Handle) -> Result<(), JobFailure> {
        // SAFETY: the buffer is live and locked by this thread.
        ok(unsafe { (self.api.unlock_buffer)(buffer) }).map_err(|()| JobFailure::Error)
    }

    /// Frees the buffers of tensors that will not be kept.
    fn free_tensors(&self, tensors: &[Tensor]) {
        for tensor in tensors {
            // SAFETY: each buffer was made by LiteRT, is not locked, and is not used again.
            unsafe { (self.api.destroy_buffer)(tensor.buffer) };
        }
    }
}

impl Drop for Runtime {
    /// Frees in the reverse order of making: buffers, compiled model, options, model,
    /// environment. The library itself is unloaded after, when `api` is dropped.
    fn drop(&mut self) {
        for signature in &self.signatures {
            self.free_tensors(&signature.inputs);
            self.free_tensors(&signature.outputs);
        }
        // SAFETY: each handle is null or was made by LiteRT and is freed once, after
        // everything that depends on it.
        unsafe {
            if !self.compiled.is_null() {
                (self.api.destroy_compiled)(self.compiled);
            }
            if !self.options.is_null() {
                (self.api.destroy_options)(self.options);
            }
            if !self.model.is_null() {
                (self.api.destroy_model)(self.model);
            }
            if !self.environment.is_null() {
                (self.api.destroy_environment)(self.environment);
            }
        }
    }
}

/// The functions of the C API, looked up in the loaded library.
fn load_api(library: Library) -> Result<Api, LoadError> {
    // SAFETY: each symbol is given the type its declaration in the LiteRT 2.5.0 C headers has;
    // the pointers are used only while `library` stays loaded, which `Api` ensures by holding it.
    unsafe {
        Ok(Api {
            create_environment: symbol(&library, b"LiteRtCreateEnvironment\0")?,
            destroy_environment: symbol(&library, b"LiteRtDestroyEnvironment\0")?,
            create_model: symbol(&library, b"LiteRtCreateModelFromFile\0")?,
            destroy_model: symbol(&library, b"LiteRtDestroyModel\0")?,
            count_signatures: symbol(&library, b"LiteRtGetNumModelSignatures\0")?,
            signature: symbol(&library, b"LiteRtGetModelSignature\0")?,
            signature_key: symbol(&library, b"LiteRtGetSignatureKey\0")?,
            count_inputs: symbol(&library, b"LiteRtGetNumSignatureInputs\0")?,
            count_outputs: symbol(&library, b"LiteRtGetNumSignatureOutputs\0")?,
            input_tensor: symbol(&library, b"LiteRtGetSignatureInputTensorByIndex\0")?,
            output_tensor: symbol(&library, b"LiteRtGetSignatureOutputTensorByIndex\0")?,
            ranked_type: symbol(&library, b"LiteRtGetRankedTensorType\0")?,
            create_options: symbol(&library, b"LiteRtCreateOptions\0")?,
            destroy_options: symbol(&library, b"LiteRtDestroyOptions\0")?,
            set_accelerators: symbol(&library, b"LiteRtSetOptionsHardwareAccelerators\0")?,
            create_opaque: symbol(&library, b"LiteRtCreateOpaqueOptions\0")?,
            destroy_opaque: symbol(&library, b"LiteRtDestroyOpaqueOptions\0")?,
            add_opaque: symbol(&library, b"LiteRtAddOpaqueOptions\0")?,
            create_compiled: symbol(&library, b"LiteRtCreateCompiledModel\0")?,
            destroy_compiled: symbol(&library, b"LiteRtDestroyCompiledModel\0")?,
            create_buffer: symbol(&library, b"LiteRtCreateManagedTensorBuffer\0")?,
            destroy_buffer: symbol(&library, b"LiteRtDestroyTensorBuffer\0")?,
            lock_buffer: symbol(&library, b"LiteRtLockTensorBuffer\0")?,
            unlock_buffer: symbol(&library, b"LiteRtUnlockTensorBuffer\0")?,
            run: symbol(&library, b"LiteRtRunCompiledModel\0")?,
            _library: library,
        })
    }
}

/// One function of the library, copied out as a pointer.
///
/// # Safety
///
/// `T` is the function pointer type of the symbol's C declaration, and the pointer is not
/// called after `library` is unloaded.
unsafe fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, LoadError> {
    // SAFETY: passed on to the caller, as this function's contract says.
    unsafe { library.get::<T>(name) }
        .map(|found| *found)
        .map_err(|_| refused("LiteRT function"))
}

/// The deleter given with the CPU options: the payload is the runtime's own CString, freed by
/// Rust when the runtime is dropped.
extern "C" fn keep(_payload: *mut c_void) {}

/// The count of signatures, inputs or outputs, when it is at most [`COUNT_MAX`].
fn within_count(count: usize) -> Option<usize> {
    (count <= COUNT_MAX).then_some(count)
}

/// The shape and size in bytes of a dense fixed-shape 32-bit tensor; `None` for anything else,
/// a strided layout included.
fn shape_of(kind: &RankedTensorType) -> Option<(Vec<usize>, usize)> {
    if kind.element_type != ELEMENT_FLOAT32 && kind.element_type != ELEMENT_INT32 {
        return None;
    }
    if kind.layout.rank_and_flags & STRIDES_BIT != 0 {
        return None;
    }
    let rank = usize::try_from(kind.layout.rank_and_flags & RANK_BITS).ok()?;
    let mut shape = Vec::new();
    let mut elements = 1_usize;
    for dimension in kind.layout.dimensions.get(..rank)? {
        let size = usize::try_from(*dimension).ok().filter(|size| *size > 0)?;
        elements = elements.checked_mul(size)?;
        shape.push(size);
    }
    Some((shape, elements.checked_mul(ELEMENT_BYTES)?))
}

/// A status: `Ok` when it is `kLiteRtStatusOk`.
fn ok(status: Status) -> Result<(), ()> {
    if status == STATUS_OK { Ok(()) } else { Err(()) }
}

/// The load error for a part of LiteRT that did not load.
const fn refused(what: &'static str) -> LoadError {
    LoadError::Refused(what)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(element_type: i32, dimensions: &[i32]) -> RankedTensorType {
        let mut layout = Layout {
            rank_and_flags: u32::try_from(dimensions.len()).unwrap(),
            dimensions: [0; RANK_MAX],
            strides: [0; RANK_MAX],
        };
        layout.dimensions[..dimensions.len()].copy_from_slice(dimensions);
        RankedTensorType {
            element_type,
            layout,
        }
    }

    #[test]
    fn a_fixed_shape_has_its_size_in_bytes() {
        let found = shape_of(&kind(ELEMENT_FLOAT32, &[1, 207, 288]));
        assert_eq!(found, Some((vec![1, 207, 288], 207 * 288 * 4)));
    }

    #[test]
    fn dynamic_shapes_and_other_types_are_not_taken() {
        assert_eq!(shape_of(&kind(ELEMENT_INT32, &[1, -1])), None);
        assert_eq!(shape_of(&kind(9, &[1, 64])), None);
    }

    // covers: REQ-TFLITE-001
    #[test]
    fn strided_layouts_and_too_many_tensors_are_refused() {
        let mut strided = kind(ELEMENT_INT32, &[1, 64]);
        strided.layout.rank_and_flags |= STRIDES_BIT;
        strided.layout.strides[..2].copy_from_slice(&[64, 1]);
        assert_eq!(shape_of(&strided), None);
        assert_eq!(within_count(COUNT_MAX), Some(COUNT_MAX));
        assert_eq!(within_count(COUNT_MAX + 1), None);
        assert_eq!(within_count(0), Some(0));
    }

    // covers: REQ-TFLITE-001
    #[test]
    fn a_missing_or_wrong_library_is_a_load_error() {
        let missing = Runtime::load("/no/such/libLiteRt.so", "/no/model.tflite", 1);
        assert!(matches!(missing, Err(LoadError::Refused("LiteRT library"))));
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let not_a_library = Runtime::load(manifest, "/no/model.tflite", 1);
        assert!(matches!(
            not_a_library,
            Err(LoadError::Refused("LiteRT library"))
        ));
    }
}
