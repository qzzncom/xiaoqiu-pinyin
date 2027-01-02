//! A sparse correction to the frozen Nova v1 output projection shared by the
//! offline trainer and IME. No sentences, filenames or KV cache in this file.
use crate::model::{dot, DIM};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub const MAX_ROWS: usize = 192;
pub const WIDTH: usize = DIM + 1; // final feature = intercept
const MAGIC: &[u8] = b"XQH1NV01";
const BAD: &str = "个人模型损坏或版本不匹配，请重新训练";
pub const LIMIT: f32 = 2.5;
pub fn han(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0x20000..=0x323af)
}

pub fn adjust(raw: f32) -> f32 {
    LIMIT * (raw / LIMIT).tanh()
}

pub struct Head {
    pub chars: Vec<char>,
    center: Vec<f32>,
    scale: Vec<f32>,
    pub weights: Vec<f32>,
}

impl Head {
    pub fn fit_scaler(chars: Vec<char>, x: &[f32]) -> Self {
        let n = (x.len() / WIDTH) as f64;
        let mut mean = [0f64; DIM];
        let mut squares = [0f64; DIM];
        for sample in x.chunks_exact(WIDTH) {
            for j in 0..DIM {
                let v = sample[j] as f64;
                mean[j] += v;
                squares[j] += v * v;
            }
        }
        let mut center = Vec::with_capacity(DIM);
        let mut scale = Vec::with_capacity(DIM);
        for i in 0..DIM {
            let m = mean[i] / n;
            center.push(m as f32);
            scale.push((squares[i] / n - m * m).max(1e-6).sqrt().recip() as f32);
        }
        Head {
            weights: vec![0.; chars.len() * WIDTH],
            chars,
            center,
            scale,
        }
    }

    pub fn normalize(&self, x: &mut [f32]) {
        for j in 0..DIM {
            x[j] = ((x[j] - self.center[j]) * self.scale[j]).clamp(-4., 4.) / (DIM as f32).sqrt();
        }
        x[DIM] = 1.;
    }

    pub fn predict(&self, h: &[f32; DIM]) -> Vec<f32> {
        let mut out = vec![0.; self.chars.len()];
        self.predict_into(h, &mut out);
        out
    }

    pub(crate) fn predict_into(&self, h: &[f32; DIM], out: &mut [f32]) {
        let mut x = [0.; WIDTH];
        x[..DIM].copy_from_slice(h);
        self.normalize(&mut x);
        for (score, weights) in out.iter_mut().zip(self.weights.chunks_exact(WIDTH)) {
            *score = adjust(dot(weights.try_into().unwrap(), &x));
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut data = MAGIC.to_vec();
        data.extend_from_slice(&(self.chars.len() as u32).to_le_bytes());
        for &ch in &self.chars {
            data.extend_from_slice(&(ch as u32).to_le_bytes());
        }
        for v in self.center.iter().chain(&self.scale).chain(&self.weights) {
            if !v.is_finite() || v.abs() > 1e5 {
                return Err("个人模型数值异常，未保存".into());
            }
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|_| "请确认保存目录可写，并使用尚不存在的文件名")?;
        if file.write_all(&data).and_then(|_| file.sync_all()).is_err() {
            let _ = fs::remove_file(path);
            return Err("个人模型写入失败，请检查可用磁盘空间".into());
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let error = "无法读取个人模型";
        let meta = path.symlink_metadata().map_err(|_| error)?;
        if !meta.is_file() {
            return Err("请选择个人训练模型文件".into());
        }
        if meta.len() > 1 << 20 {
            return Err(BAD.into());
        }
        let file = File::open(path).map_err(|_| error)?;
        let opened = file.metadata().map_err(|_| error)?;
        if !opened.is_file() || (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
            return Err(error.into());
        }
        let mut data = Vec::with_capacity(meta.len() as usize);
        file.take(1 << 20)
            .read_to_end(&mut data)
            .map_err(|_| error)?;
        Self::parse(&data).ok_or_else(|| BAD.into())
    }
    fn parse(data: &[u8]) -> Option<Self> {
        let mut numbers = data
            .strip_prefix(MAGIC)?
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let k = numbers.next()? as usize;
        if !(1..=MAX_ROWS).contains(&k)
            || data.len() != MAGIC.len() + 4 * (1 + k + 2 * DIM + k * WIDTH)
        {
            return None;
        }
        let chars = numbers
            .by_ref()
            .take(k)
            .map(char::from_u32)
            .collect::<Option<Vec<_>>>()?;
        if chars.iter().collect::<HashSet<_>>().len() != k || chars.iter().any(|c| !han(*c)) {
            return None;
        }
        let mut params: Vec<_> = numbers.map(f32::from_bits).collect();
        if params.iter().any(|x| !x.is_finite() || x.abs() > 1e5) {
            return None;
        }
        let weights = params.split_off(2 * DIM);
        let scale = params.split_off(DIM);
        if scale.iter().any(|x| *x <= 0. || *x > 1001.) {
            return None;
        }
        Some(Head {
            chars,
            center: params,
            scale,
            weights,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_round_trip() {
        use std::os::unix::fs::PermissionsExt;
        let file =
            std::env::temp_dir().join(format!("test-personal-{}.xqhead", std::process::id()));
        let mut h = Head::fit_scaler(vec!['壶', '湖'], &[0.; WIDTH]);
        h.weights[DIM] = 1.5;
        h.save(&file).unwrap();
        assert!(h.save(&file).is_err());
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
        let h2 = Head::load(&file).unwrap();
        assert_eq!(h.predict(&[0.; DIM]), h2.predict(&[0.; DIM]));
        let link = file.with_extension("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(Head::load(&link).is_err());
        fs::remove_file(link).unwrap();
        let mut bytes = fs::read(&file).unwrap();
        fs::remove_file(file).unwrap();
        assert!(Head::parse(&bytes[..bytes.len() - 1]).is_none());
        bytes[24..28].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Head::parse(&bytes).is_none());
    }
}
