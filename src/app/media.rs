use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::process::{self, Deadline};

const RIFF_GUID: [u8; 16] = *b"riff\x2e\x91\xcf\x11\xa5\xd6\x28\xdb\x04\xc1\x00\x00";
const W64_GUID_SUFFIX: [u8; 12] = *b"\xf3\xac\xd3\x11\x8c\xd1\x00\xc0\x4f\x8e\xdb\x8a";
const PCM_GUID_SUFFIX: [u8; 14] = *b"\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71";
const MAX_FLAC_BLOCK_SIZE: u64 = 0x00ff_ffff;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Riff,
    Rifx,
    Rf64,
    Bw64,
    W64,
}

impl Container {
    fn number(self, bytes: [u8; 4]) -> u32 {
        if self == Self::Rifx {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn short(self, bytes: [u8; 2]) -> u16 {
        if self == Self::Rifx {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }
    }

    fn demuxer(self) -> &'static str {
        if self == Self::W64 {
            "w64"
        } else {
            "wav"
        }
    }

    fn application_id(self) -> Option<&'static [u8; 4]> {
        match self {
            Self::Riff | Self::Rf64 => Some(b"riff"),
            Self::W64 => Some(b"w64 "),
            Self::Rifx | Self::Bw64 => None,
        }
    }
}

struct Format {
    channels: u16,
    rate: u32,
    block_align: u16,
    pcm_depth: Option<u16>,
    storage_depth: u16,
}

pub(crate) struct Wav {
    container: Container,
    format: Format,
    frames: Option<u64>,
    foreign_blocks: Vec<(u64, u64)>,
    complete_metadata: bool,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Wav {
    pub(crate) fn inspect(path: &Path, deadline: Deadline) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut header = [0; 40];
        file.read_exact(&mut header[..12])?;
        let container = match (&header[..4], &header[8..12]) {
            (b"RIFF", b"WAVE") => Container::Riff,
            (b"RIFX", b"WAVE") => Container::Rifx,
            (b"RF64", b"WAVE") => Container::Rf64,
            (b"BW64", b"WAVE") => Container::Bw64,
            (b"riff", _) => Container::W64,
            _ => return Err(invalid("输入不是受支持的 WAV 容器")),
        };
        let mut large_data = None;
        let (mut offset, declared_end, chunk_header, alignment) = match container {
            Container::W64 => {
                file.read_exact(&mut header[12..40])?;
                if header[..16] != RIFF_GUID
                    || &header[24..28] != b"wave"
                    || header[28..40] != W64_GUID_SUFFIX
                {
                    return Err(invalid("无效的 Wave64 文件头"));
                }
                (
                    40,
                    u64::from_le_bytes(header[16..24].try_into().unwrap()),
                    24,
                    8,
                )
            }
            Container::Rf64 | Container::Bw64 => {
                let mut size = [0; 36];
                file.read_exact(&mut size)?;
                if &size[..4] != b"ds64" || u32::from_le_bytes(size[4..8].try_into().unwrap()) < 28
                {
                    return Err(invalid("RF64/BW64 缺少有效 ds64 块"));
                }
                large_data = Some(u64::from_le_bytes(size[16..24].try_into().unwrap()));
                let end = u64::from_le_bytes(size[8..16].try_into().unwrap())
                    .checked_add(8)
                    .ok_or_else(|| invalid("RF64/BW64 大小溢出"))?;
                (12, end, 8, 2)
            }
            _ => (
                12,
                u64::from(container.number(header[4..8].try_into().unwrap())) + 8,
                8,
                2,
            ),
        };
        if declared_end < offset || declared_end > len {
            return Err(invalid("WAV 文件不完整或容器声明大小无效"));
        }
        // Bytes outside the declared container cannot be restored from standard foreign blocks.
        let mut complete_metadata = declared_end == len;
        let mut foreign_blocks = vec![(0, offset)];
        let mut format = None;
        let mut audio_size = None;
        while offset < declared_end {
            deadline.check()?;
            if declared_end - offset < chunk_header || foreign_blocks.len() >= 65_536 {
                return Err(invalid("WAV 块头不完整或块数量超限"));
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut chunk = [0; 24];
            file.read_exact(&mut chunk[..chunk_header as usize])?;
            let id = &chunk[..4];
            let data = if container == Container::W64 {
                u64::from_le_bytes(chunk[16..24].try_into().unwrap())
                    .checked_sub(chunk_header)
                    .ok_or_else(|| invalid("无效的 Wave64 块大小"))?
            } else {
                let size = container.number(chunk[4..8].try_into().unwrap());
                if id == b"data" && size == u32::MAX {
                    large_data.ok_or_else(|| invalid("WAV 数据块大小未知"))?
                } else {
                    u64::from(size)
                }
            };
            let total = chunk_header
                .checked_add(data)
                .and_then(|size| size.checked_add((alignment - size % alignment) % alignment))
                .ok_or_else(|| invalid("WAV 块大小溢出"))?;
            if total > declared_end - offset {
                return Err(invalid("WAV 数据或块填充被截断"));
            }
            let known_guid = container != Container::W64 || chunk[4..16] == W64_GUID_SUFFIX;
            match id {
                b"fmt " if known_guid => {
                    if format.is_some() || audio_size.is_some() || data < 16 {
                        return Err(invalid("WAV 格式块缺失、重复或顺序无效"));
                    }
                    let mut payload = [0; 40];
                    file.read_exact(&mut payload[..data.min(40) as usize])?;
                    format = Some(read_format(container, &payload, data)?);
                }
                b"data" if known_guid => {
                    if format.is_none() || audio_size.replace(data).is_some() {
                        return Err(invalid("WAV 数据块缺少格式定义或重复"));
                    }
                    let tail = total - chunk_header - data;
                    if tail != 0 {
                        let mut padding = [0; 7];
                        file.seek(SeekFrom::Start(offset + chunk_header + data))?;
                        file.read_exact(&mut padding[..tail as usize])?;
                        complete_metadata &= padding[..tail as usize].iter().all(|byte| *byte == 0);
                    }
                }
                _ => {}
            }
            let foreign_size = if id == b"data" && known_guid {
                chunk_header
            } else {
                total
            };
            complete_metadata &= foreign_size <= MAX_FLAC_BLOCK_SIZE - 4;
            foreign_blocks.push((offset, foreign_size));
            offset += total;
        }

        let format = format.ok_or_else(|| invalid("WAV 缺少格式块"))?;
        let size = audio_size.ok_or_else(|| invalid("WAV 缺少音频块"))?;
        let frames = match format.pcm_depth {
            Some(_) if size % u64::from(format.block_align) != 0 => {
                return Err(invalid("WAV 音频块包含不完整的 PCM 帧"));
            }
            Some(_) => Some(size / u64::from(format.block_align)),
            None => None,
        };
        Ok(Self {
            container,
            format,
            frames,
            foreign_blocks,
            complete_metadata,
        })
    }

    pub(crate) fn encode(
        &self,
        source: &Path,
        destination: &Path,
        level: u8,
        deadline: Deadline,
    ) -> Result<(), String> {
        let mut command = process::ffmpeg();
        command
            .args([
                "-protocol_whitelist",
                "file",
                "-f",
                self.container.demuxer(),
                "-i",
            ])
            .arg(source)
            .args([
                "-map",
                "0:a:0",
                "-map_metadata",
                "0",
                "-c:a",
                "flac",
                "-compression_level",
            ])
            .arg(level.to_string());
        if self.format.pcm_depth.is_some_and(|depth| depth > 24) {
            command.args(["-strict", "experimental", "-bits_per_raw_sample", "32"]);
        }
        command.args(["-y", "-f", "flac"]).arg(destination);
        process::run(&mut command, deadline, false)?;
        Ok(())
    }

    pub(crate) fn verify(
        &self,
        source: &Path,
        output: &Path,
        deadline: Deadline,
    ) -> Result<Flac, String> {
        let flac = Flac::inspect(output).map_err(|e| e.to_string())?;
        if flac.rate != self.format.rate
            || u16::from(flac.channels) != self.format.channels
            || self.frames.is_some_and(|frames| frames != flac.frames)
        {
            return Err("FLAC 的声道、采样率或帧数与源文件不一致".into());
        }
        let source_digest = sample_digest(source, self.container.demuxer(), deadline)?;
        let output_digest = sample_digest(output, "flac", deadline)?;
        if source_digest != output_digest {
            return Err("解码后的 FLAC 样本与源 WAV 不一致".into());
        }
        Ok(flac)
    }

    pub(crate) fn preserve_metadata(
        &self,
        source: &Path,
        encoded: &Path,
        flac: &Flac,
        mut output: &File,
        deadline: Deadline,
    ) -> io::Result<bool> {
        let mut encoded = File::open(encoded)?;
        let application = self.container.application_id().filter(|_| {
            self.complete_metadata
                && self.format.pcm_depth == Some(u16::from(flac.depth))
                && self.format.storage_depth == u16::from(flac.depth).div_ceil(8) * 8
        });
        if let Some(id) = application {
            let mut source = File::open(source)?;
            let mut streaminfo = [0; 42];
            encoded.read_exact(&mut streaminfo)?;
            let last = streaminfo[4] & 0x80;
            streaminfo[4] &= 0x7f;
            output.write_all(&streaminfo)?;
            for (index, &(offset, length)) in self.foreign_blocks.iter().enumerate() {
                let size = ((length + 4) as u32).to_be_bytes();
                let flag = if index + 1 == self.foreign_blocks.len() {
                    last
                } else {
                    0
                };
                output.write_all(&[2 | flag, size[1], size[2], size[3]])?;
                output.write_all(id)?;
                source.seek(SeekFrom::Start(offset))?;
                copy_with_deadline(
                    (&mut source).take(length),
                    &mut output,
                    deadline,
                    Some(length),
                )?;
            }
        }
        copy_with_deadline(encoded, output, deadline, None)?;
        Ok(application.is_some())
    }
}

fn read_format(container: Container, format: &[u8; 40], size: u64) -> io::Result<Format> {
    let mut codec = container.short(format[..2].try_into().unwrap());
    let channels = container.short(format[2..4].try_into().unwrap());
    let rate = container.number(format[4..8].try_into().unwrap());
    let block_align = container.short(format[12..14].try_into().unwrap());
    let storage_depth = container.short(format[14..16].try_into().unwrap());
    let mut valid_depth = storage_depth;
    if codec == 0xfffe {
        if size < 40 || format[26..40] != PCM_GUID_SUFFIX {
            return Err(invalid("不支持此 WAVE_FORMAT_EXTENSIBLE 子格式"));
        }
        codec = u16::from_le_bytes(format[24..26].try_into().unwrap());
        let declared = container.short(format[18..20].try_into().unwrap());
        if declared != 0 {
            valid_depth = declared;
        }
    }
    if codec == 3 {
        return Err(invalid("整数 FLAC 无法无损保存浮点 WAV"));
    }
    if channels == 0 || channels > 8 || rate == 0 || block_align == 0 {
        return Err(invalid("WAV 声道、采样率或对齐值无法转换为 FLAC"));
    }
    if codec == 1
        && (valid_depth == 0
            || valid_depth > 32
            || valid_depth > storage_depth
            || storage_depth > 32
            || block_align != channels * storage_depth.div_ceil(8))
    {
        return Err(invalid("WAV PCM 位深或对齐值无效"));
    }
    Ok(Format {
        channels,
        rate,
        block_align,
        storage_depth,
        pcm_depth: (codec == 1).then_some(valid_depth),
    })
}

fn sample_digest(path: &Path, demuxer: &str, deadline: Deadline) -> Result<String, String> {
    let mut command = process::ffmpeg();
    command
        .args(["-protocol_whitelist", "file", "-f", demuxer, "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-c:a",
            "pcm_f64le",
            "-f",
            "hash",
            "-hash",
            "sha256",
            "-",
        ]);
    let text = process::run(&mut command, deadline, true)?;
    let value = text.trim().strip_prefix("SHA256=").unwrap_or_default();
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("FFmpeg 未返回有效的样本摘要".into());
    }
    Ok(value.to_owned())
}

pub(crate) struct Flac {
    rate: u32,
    channels: u8,
    depth: u8,
    frames: u64,
}

impl Flac {
    fn inspect(path: &Path) -> io::Result<Self> {
        let mut header = [0; 42];
        File::open(path)?.read_exact(&mut header)?;
        if &header[..4] != b"fLaC" || header[4] & 0x7f != 0 || header[5..8] != [0, 0, 34] {
            return Err(invalid("输出缺少有效的 FLAC STREAMINFO"));
        }
        let fields = u64::from_be_bytes(header[18..26].try_into().unwrap());
        Ok(Self {
            rate: (fields >> 44) as u32,
            channels: ((fields >> 41) & 7) as u8 + 1,
            depth: ((fields >> 36) & 31) as u8 + 1,
            frames: fields & ((1 << 36) - 1),
        })
    }
}

fn copy_with_deadline(
    mut input: impl Read,
    mut output: impl Write,
    deadline: Deadline,
    expected: Option<u64>,
) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    let mut copied = 0;
    loop {
        deadline.check()?;
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        output.write_all(&buffer[..count])?;
        copied += count as u64;
    }
    if expected.is_some_and(|length| copied != length) {
        return Err(invalid("无法完整复制 WAV 元数据"));
    }
    Ok(())
}
