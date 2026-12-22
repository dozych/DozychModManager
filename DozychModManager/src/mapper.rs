//! Порт CompositeMapper из TMM (Model/CompositeMapper.cpp).
//!
//! Умеет:
//! - расшифровывать/зашифровывать CompositePackageMapper.dat
//! - загружать записи (CompositeEntry) из файла
//! - изменять записи и сохранять обратно
//!
//! Формат файла (после расшифровки):
//!   <filename>?<objectPath>,<compositeName>,<offset>,<size>,|<...>|!
//! где группы разделены `!`, записи внутри группы — `,` и `|`.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Ключ перестановки байтов внутри 16-байтового блока.
const KEY1: [u8; 16] = [12, 6, 9, 4, 3, 14, 1, 10, 13, 2, 7, 15, 0, 8, 5, 11];

/// Ключ XOR-шифрования.
const KEY2: &[u8] = b"GeneratePackageMapper";

/// Одна запись композитного пакета.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeEntry {
    pub filename: String,
    pub object_path: String,
    pub composite_name: String,
    pub offset: i32,
    pub size: i32,
}

/// Файл CompositePackageMapper.dat: загрузка, сохранение, управление записями.
pub struct CompositeMapperFile {
    source_path: PathBuf,
    cached_map: Option<Vec<u8>>,
    entries: HashMap<String, CompositeEntry>,
    order: Vec<String>,
}

impl CompositeMapperFile {
    /// Открывает и расшифровывает mapper-файл.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        let decrypted = decrypt_mapper(&path)?;

        let mut mapper = Self {
            source_path: path,
            cached_map: None,
            entries: HashMap::new(),
            order: Vec::new(),
        };
        mapper.deserialize(&decrypted)?;
        Ok(mapper)
    }

    /// Перезагружает файл с диска.
    pub fn reload(&mut self) -> io::Result<()> {
        let decrypted = decrypt_mapper(&self.source_path)?;
        self.entries.clear();
        self.order.clear();
        self.deserialize(&decrypted)?;
        self.cached_map = None;
        Ok(())
    }

    /// Сохраняет текущее состояние на диск (шифрует и перезаписывает файл).
    pub fn save(&mut self) -> io::Result<()> {
        let serialized = self.serialize();
        encrypt_mapper(&self.source_path, &serialized)?;
        self.cached_map = Some(serialized);
        Ok(())
    }

    /// Возвращает запись по полному имени композитного пакета.
    pub fn get(&self, composite_name: &str) -> Option<&CompositeEntry> {
        self.entries.get(composite_name)
    }

    /// Возвращает все записи в порядке добавления.
    pub fn entries(&self) -> impl Iterator<Item = &CompositeEntry> {
        self.order.iter().filter_map(|name| self.entries.get(name))
    }

    /// Количество записей.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пустой ли mapper.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Добавляет или заменяет запись.
    pub fn upsert(&mut self, entry: CompositeEntry) {
        let key = entry.composite_name.clone();
        if !self.entries.contains_key(&key) {
            self.order.push(key.clone());
        }
        self.entries.insert(key, entry);
        self.cached_map = None;
    }

    /// Удаляет запись по имени композитного пакета.
    pub fn remove(&mut self, composite_name: &str) -> Option<CompositeEntry> {
        let removed = self.entries.remove(composite_name);
        if removed.is_some() {
            self.order.retain(|name| name != composite_name);
            self.cached_map = None;
        }
        removed
    }

    /// Разбор расшифрованных байтов в записи.
    fn deserialize(&mut self, data: &[u8]) -> io::Result<()> {
        let text =
            std::str::from_utf8(data).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        self.entries.clear();
        self.order.clear();

        let mut pos_end = 0usize;
        while let Some(qpos_rel) = text[pos_end..].find('?') {
            let qpos = pos_end + qpos_rel;
            let filename = &text[pos_end..qpos];

            // Находим '!' — конец группы.
            let bang_rel = text[qpos..].find('!').ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "missing '!' delimiter")
            })?;
            let group_end = qpos + bang_rel;

            // Внутри группы записи разделены '|'.
            let mut p = qpos + 1;
            while p < group_end {
                let rec_end = text[p..group_end]
                    .find('|')
                    .map(|i| p + i)
                    .unwrap_or(group_end);

                let record = &text[p..rec_end];
                let parts: Vec<&str> = record
                    .strip_suffix(',')
                    .unwrap_or(record)
                    .split(',')
                    .collect();
                if parts.len() != 4 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid record: {record:?}"),
                    ));
                }

                let entry = CompositeEntry {
                    filename: filename.to_string(),
                    object_path: parts[0].to_string(),
                    composite_name: parts[1].to_string(),
                    offset: parts[2].parse().map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "invalid offset")
                    })?,
                    size: parts[3]
                        .parse()
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid size"))?,
                };

                let key = entry.composite_name.clone();
                if !self.entries.contains_key(&key) {
                    self.order.push(key.clone());
                }
                self.entries.insert(key, entry);

                if rec_end >= group_end {
                    break;
                }
                p = rec_end + 1; // пропускаем '|'
            }

            pos_end = group_end + 1; // пропускаем '!'
        }

        Ok(())
    }

    /// Сериализация записей в байты для последующего шифрования.
    fn serialize(&self) -> Vec<u8> {
        if let Some(cached) = &self.cached_map {
            return cached.clone();
        }

        // Группируем по filename (BTreeMap → детерминированный порядок).
        let mut groups: BTreeMap<&str, Vec<&CompositeEntry>> = BTreeMap::new();
        for name in &self.order {
            if let Some(entry) = self.entries.get(name) {
                groups
                    .entry(entry.filename.as_str())
                    .or_default()
                    .push(entry);
            }
        }

        let mut out = String::new();
        for (filename, list) in groups {
            out.push_str(filename);
            out.push('?');
            for entry in list {
                out.push_str(&entry.object_path);
                out.push(',');
                out.push_str(&entry.composite_name);
                out.push(',');
                out.push_str(&entry.offset.to_string());
                out.push(',');
                out.push_str(&entry.size.to_string());
                out.push_str(",|");
            }
            out.push('!');
        }

        out.into_bytes()
    }
}

/// Шифрует `decrypted` и записывает результат в `path`.
pub fn encrypt_mapper(path: &Path, decrypted: &[u8]) -> io::Result<()> {
    let mut encrypted = vec![0u8; decrypted.len()];

    // 1. XOR с Key2.
    for (i, byte) in decrypted.iter().enumerate() {
        encrypted[i] = byte ^ KEY2[i % KEY2.len()];
    }

    // 2. Обмен элементов (swap).
    let mut a = 1usize;
    let mut b = encrypted.len().saturating_sub(1);
    let mut count = (encrypted.len() / 2 + 1) / 2;
    while count > 0 && a < b {
        encrypted.swap(a, b);
        a += 2;
        b = b.saturating_sub(2);
        count -= 1;
    }

    // 3. Перестановка блоков по 16 байт с помощью Key1.
    let mut tmp = [0u8; 16];
    for chunk in encrypted.chunks_exact_mut(16) {
        tmp.copy_from_slice(chunk);
        for (idx, &key_byte) in KEY1.iter().enumerate() {
            chunk[idx] = tmp[key_byte as usize];
        }
    }

    // 4. Запись в файл.
    let mut file = File::create(path)?;
    file.write_all(&encrypted)?;
    file.sync_all()?;
    Ok(())
}

/// Читает файл и расшифровывает его.
pub fn decrypt_mapper(path: &Path) -> io::Result<Vec<u8>> {
    let mut encrypted = Vec::new();
    File::open(path)?.read_to_end(&mut encrypted)?;

    let mut decrypted = vec![0u8; encrypted.len()];

    // 1. Обратная перестановка блоков по 16 байт.
    for (chunk_enc, chunk_dec) in encrypted.chunks(16).zip(decrypted.chunks_mut(16)) {
        if chunk_enc.len() == 16 {
            for (idx, &key_byte) in KEY1.iter().enumerate() {
                chunk_dec[key_byte as usize] = chunk_enc[idx];
            }
        } else {
            chunk_dec.copy_from_slice(chunk_enc);
        }
    }

    // 2. Обратный обмен элементов.
    let mut a = 1usize;
    let mut b = decrypted.len().saturating_sub(1);
    let mut count = (decrypted.len() / 2 + 1) / 2;
    while count > 0 && a < b {
        decrypted.swap(a, b);
        a += 2;
        b = b.saturating_sub(2);
        count -= 1;
    }

    // 3. XOR с Key2.
    for (i, byte) in decrypted.iter_mut().enumerate() {
        *byte ^= KEY2[i % KEY2.len()];
    }

    Ok(decrypted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let sample = b"file1.gpk?path/a,compA,100,50,|path/b,compB,200,60,|!file2.gpk?path/c,compC,300,70,|!";
        let mut mapper = CompositeMapperFile {
            source_path: PathBuf::new(),
            cached_map: None,
            entries: HashMap::new(),
            order: Vec::new(),
        };
        mapper.deserialize(sample).unwrap();
        assert_eq!(mapper.entries.len(), 3);
        assert_eq!(mapper.get("compA").unwrap().offset, 100);
        assert_eq!(mapper.get("compC").unwrap().size, 70);

        let serialized = mapper.serialize();
        assert_eq!(serialized, sample);
    }
}
