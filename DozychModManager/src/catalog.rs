use std::{io::{self,Read,Seek,SeekFrom},fs::{self,File},path::{Path,PathBuf},collections::{BTreeMap,BTreeSet}};
use sha2::{Sha256,Digest};
const MAGIC:u32=0x9E2A83C1;
fn check(ok:bool)->io::Result<()>{
 if ok {Ok(())}else{Err(io::Error::other("Повреждён заголовок GPK"))}
}
fn word(f:&mut File,pos:u64)->io::Result<u32>{
 f.seek(SeekFrom::Start(pos))?;
 let mut b=[0;4];f.read_exact(&mut b)?; Ok(u32::from_le_bytes(b))
}
fn string(f:&mut File,pos:u64,end:u64)->io::Result<String>{
 let n=word(f,pos)? as i32;
 check(n.unsigned_abs()<=1024)?;
 let len=n.unsigned_abs() as usize * if n<0{2}else{1};
 check(pos+4+len as u64<=end)?;
 let mut b=vec![0;len]; f.read_exact(&mut b)?;
 let s=if n<0{String::from_utf16_lossy(&b.chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect::<Vec<_>>())}else{String::from_utf8_lossy(&b).into_owned()};
 Ok(s.trim_end_matches('\0').to_owned())
}
#[derive(Default)]
pub struct Info{pub kind:&'static str,pub title:String,pub targets:Vec<String>}
pub fn inspect(p:&Path)->io::Result<Info>{
 if !p.is_file(){
 let v:serde_json::Value=serde_json::from_slice(&fs::read(p.with_extension("mod").join("manifest.json"))?)?;
 return Ok(Info{kind:"ZIP",title:format!("{} · {}",v["name"].as_str().unwrap_or_default(),v["version"].as_str().unwrap_or_default()),targets:v["files"].as_array().ok_or_else(||io::Error::other("Ошибка ZIP"))?.iter().filter_map(|x|x["target"].as_str().map(String::from)).collect()})
 }
 let mut f=File::open(p)?;let n=f.metadata()?.len();
 check(n>=16 && word(&mut f,0)?==MAGIC)?;
 let mut info=Info{kind:"GPK",..Default::default()};
 let mut offsets=vec![0];let mut end=n;
 if word(&mut f,n-4)?==MAGIC{
 check(n>=36)?;
 let size=word(&mut f,n-8)? as u64;
 let count=word(&mut f,n-12)? as u64;
 let table=word(&mut f,n-16)? as u64;
 let legacy=word(&mut f,n-36)?==MAGIC;
 let footer=if legacy{36}else{52};
 check(size>=footer && size<=n && (1..=16384).contains(&count) && table+4*count<=n-footer)?;
 end=n-size;
 if !legacy{let e=word(&mut f,n-40)? as u64;if e!=0{check(e<=end)?;end=e}}
 let mut fields=Vec::new();
 for d in [24,28,20]{let pos=word(&mut f,n-d)? as u64;fields.push(string(&mut f,pos,n-footer)?)}
 info.kind="TMM";info.title=fields.join(" · ");
 offsets.clear();
 for i in 0..count{let off=word(&mut f,table+i*4)? as u64;check(off<end && offsets.last().is_none_or(|x|*x<off))?;offsets.push(off)}
 }
 offsets.push(end);
 for pair in offsets.windows(2){
 let pos=pair[0];check(word(&mut f,pos)?==MAGIC)?;
 let folder=string(&mut f,pos+12,pair[1])?;
 if let Some(obj)=folder.strip_prefix("MOD:").filter(|s|!s.is_empty()){info.targets.push(obj.into())}else if info.kind=="TMM"{check(false)?}
 }
 Ok(info)
}
pub fn home()->PathBuf{PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("DozychModManager")}
#[derive(serde::Serialize,serde::Deserialize,Default)]
pub struct Profiles{pub active:String,pub sets:BTreeMap<String,BTreeSet<PathBuf>>,pub history:Vec<String>}
impl Profiles{
 pub fn save(&mut self,msg:String)->io::Result<()>{
 self.history.insert(0,format!("{} · {}",std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs(),msg));self.history.truncate(100);
 let mut tmp=tempfile::NamedTempFile::new_in(home())?;
 serde_json::to_writer(&mut tmp,self)?;tmp.as_file().sync_all()?;tmp.persist(home().join("profiles.json"))?;Ok(())
 }
}
fn digest(p:&Path)->io::Result<String>{
 let mut h=Sha256::new();check(io::copy(&mut File::open(p)?,&mut h)?>0)?;
 Ok(format!("{:x}",h.finalize()))
}
fn copy_checked(src:&Path,dst:&Path,expected:&str,replace:bool)->io::Result<()>{
 let mut temp=tempfile::NamedTempFile::new_in(dst.parent().unwrap())?;
 io::copy(&mut File::open(src)?,&mut temp)?;temp.as_file().sync_all()?;
 if digest(temp.path())?!=expected{return Err(io::Error::other("Копия не прошла проверку"))}
 if replace{temp.persist(dst)?;}else{temp.persist_noclobber(dst)?;}Ok(())
}
pub fn snapshot(index:&Path,dir:&Path,restore:Option<&str>)->io::Result<(String,String)>{
 let key=format!("{:x}",Sha256::digest(index.to_string_lossy().as_bytes()));
 let folder=dir.join(key);fs::create_dir_all(&folder)?;
 let hash=digest(index)?;let copy=folder.join(&hash);
 if !copy.exists(){copy_checked(index,&copy,&hash,false)?}
 if digest(&copy)?!=hash{return Err(io::Error::other("Повреждена резервная копия"))}
 let reference=folder.join("baseline");
 if !reference.exists(){let mut f=File::create_new(&reference)?;std::io::Write::write_all(&mut f,hash.as_bytes())?;f.sync_all()?}
 let base=fs::read_to_string(reference)?;
 if base.len()!=64||!base.bytes().all(|b|b.is_ascii_hexdigit())||digest(&folder.join(&base))?!=base{return Err(io::Error::other("Ошибка исходной копии"))}
 if let Some(previous)=restore{
 if hash!=previous||digest(index)?!=hash{return Err(io::Error::other("Индекс изменился. Повторите проверку"))}
 copy_checked(&folder.join(&base),index,&base,true)?;
 return Ok(("Восстановлена первая копия".into(),base))
 }
 Ok((if hash==base{"Совпадает с первой копией"}else{"Изменён с первой проверки. Новая копия сохранена"}.into(),hash))
}
#[test]
fn restores_and_keeps_changes()->io::Result<()>{
 let d=tempfile::tempdir()?;let p=d.path().join("index");fs::write(&p,b"first")?;
 let (_,a)=snapshot(&p,d.path(),None)?;fs::write(&p,b"second")?;
 assert!(snapshot(&p,d.path(),Some(&a)).is_err());
 let (_,b)=snapshot(&p,d.path(),None)?;snapshot(&p,d.path(),Some(&b))?;
 assert_eq!(fs::read(p)?,b"first");Ok(())
}
#[test]
fn tmm_versions_and_invalid_count()->io::Result<()>{
 let d=tempfile::tempdir()?;let p=d.path().join("demo.gpk");
 for old in [true,false]{
 let mut b=Vec::new();
 let mut offsets=vec![];
 for name in ["MOD:One","MOD:Two"]{
 offsets.push(b.len() as u32);
 b.extend(MAGIC.to_le_bytes());b.extend([0;8]);
 b.extend(8i32.to_le_bytes());b.extend(name.as_bytes());b.push(0);
 }
 let end=b.len() as u32;
 for x in offsets{b.extend(x.to_le_bytes())}
 let title=b.len() as u32;
 b.extend((-2i32).to_le_bytes());b.extend([0x2f,4,0,0]);
 let size=b.len() as u32-end+if old{36}else{52};
 if !old{for x in [0,0,0,end]{b.extend(x.to_le_bytes())}}
 for x in [if old{MAGIC}else{2},0,title,title,title,end,2,size,MAGIC]{b.extend(x.to_le_bytes())}
 fs::write(&p,&b)?;
 let info=inspect(&p)?;assert_eq!(info.targets,["One","Two"]);assert!(info.title.starts_with('Я'));
 let n=b.len();b[n-12..n-8].fill(255);fs::write(&p,b)?;assert!(inspect(&p).is_err());
 }
 Ok(())
}
#[test]
#[ignore="local Phoenix fixtures"]
fn sample_packages()->io::Result<()>{
 let dir=PathBuf::from(std::env::var_os("DOZYCH_PHOENIX_FIXTURE").unwrap());
 for name in ["ChargeBarDozych.gpk","GameStatRemastered.gpk"]{
 let info=inspect(&dir.join("fixtures").join(name))?;assert_eq!(info.kind,"GPK");assert!(info.targets.is_empty());
 }
 Ok(())
}
