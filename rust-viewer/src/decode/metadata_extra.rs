//! Detailed, read-only photographic metadata. EXIF is cheap enough for preview
//! workers; XMP/IPTC and textual container packets are read on panel demand.
use super::Metadata;
use std::fmt::{self, Write as _};
use std::fs::{File, Metadata as FileMetadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const VALUE_LIMIT: usize = 4096;
const PACKET_LIMIT: usize = 2 * 1024 * 1024;
const SCAN_LIMIT: usize = 8 * 1024 * 1024;

/// Stop formatting at a UTF-8 boundary rather than allocating an unbounded
/// string for large maker notes, embedded previews, or malicious field counts.
struct LimitedText { text: String, limit: usize, truncated: bool }
impl fmt::Write for LimitedText {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let remaining = self.limit.saturating_sub(self.text.len());
        if value.len() <= remaining { self.text.push_str(value); return Ok(()); }
        let mut boundary = remaining.min(value.len());
        while !value.is_char_boundary(boundary) { boundary -= 1; }
        self.text.push_str(&value[..boundary]); self.truncated = true; Err(fmt::Error)
    }
}
fn bounded(value: impl fmt::Display) -> String {
    let mut output = LimitedText { text: String::new(), limit: VALUE_LIMIT, truncated: false };
    let _ = write!(output, "{value}");
    if output.truncated { output.text.push_str(" … [display truncated]"); }
    output.text.trim_matches('\0').trim().to_owned()
}
fn insert(metadata: &mut Metadata, key: String, value: String) {
    if !metadata.contains_key(&key) { metadata.insert(key, value); return; }
    if metadata.get(&key) == Some(&value) { return; }
    let mut index = 2;
    while metadata.contains_key(&format!("{key}[{index}]")) { index += 1; }
    metadata.insert(format!("{key}[{index}]"), value);
}
fn blob(bytes: &[u8]) -> String {
    let mut result = format!("Opaque binary data · {} bytes", bytes.len());
    if !bytes.is_empty() {
        result.push_str(" · ");
        for (index, byte) in bytes.iter().take(24).enumerate() {
            if index > 0 { result.push(' '); }
            let _ = write!(result, "{byte:02X}");
        }
        if bytes.len() > 24 { result.push_str(" …"); }
    }
    result
}

pub(super) fn add_file_fields(stat: &FileMetadata, metadata: &mut Metadata) {
    metadata.insert("file_bytes".into(), format!("{} bytes", grouped(stat.len())));
    metadata.insert("read_only".into(), if stat.permissions().readonly() { "Yes" } else { "No" }.into());
    for (key, time) in [("file_created_at", stat.created()), ("file_modified_at", stat.modified()), ("file_accessed_at", stat.accessed())] {
        if let Ok(time) = time { metadata.insert(key.into(), utc(time)); }
    }
}
fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 { output.push(','); }
        output.push(digit);
    }
    output
}

/// Fill empty summary rows from embedded XMP, IPTC, and PNG text. EXIF values
/// already present win; the source entries themselves are kept unchanged.
pub(super) fn summarize_embedded(metadata: &mut Metadata) {
    let first = |metadata: &Metadata, keys: &[&str]| -> Option<String> {
        keys.iter().filter_map(|key| metadata.get(*key)).map(|value| value.trim()).find(|value| !value.is_empty()).map(str::to_owned)
    };
    let list = |metadata: &Metadata, prefix: &str| -> Option<String> {
        let values: Vec<&str> = metadata.iter().filter(|(key, _)| key.as_str() == prefix || key.starts_with(&format!("{prefix}/rdf:li[")) && !key.contains("/@") || key.starts_with(&format!("{prefix}[")))
            .map(|(_, value)| value.trim()).filter(|value| !value.is_empty()).collect();
        (!values.is_empty()).then(|| values.join(", "))
    };
    let fill = |metadata: &mut Metadata, key: &str, value: Option<String>| {
        if let Some(value) = value { if metadata.get(key).is_none_or(|current| current.trim().is_empty()) { metadata.insert(key.into(), value); } }
    };
    let title = first(metadata, &["XMP/dc:title/rdf:li[1]", "XMP/dc:title", "IPTC/ObjectName", "IPTC/Headline", "PNG/Title", "EXIF/Image/XPTitle"]);
    fill(metadata, "title", title);
    let description = first(metadata, &["XMP/dc:description/rdf:li[1]", "XMP/dc:description", "IPTC/CaptionAbstract", "PNG/Description", "EXIF/Image/XPComment", "JPEG/Comment", "PNG/Comment"]);
    fill(metadata, "description", description);
    let artist = first(metadata, &["XMP/dc:creator/rdf:li[1]", "XMP/dc:creator", "IPTC/Byline", "PNG/Author", "EXIF/Image/XPAuthor"]);
    fill(metadata, "artist", artist);
    let copyright = first(metadata, &["XMP/dc:rights/rdf:li[1]", "XMP/dc:rights", "IPTC/CopyrightNotice", "PNG/Copyright"]);
    fill(metadata, "copyright", copyright);
    let keywords = list(metadata, "XMP/dc:subject").or_else(|| list(metadata, "IPTC/Keywords"));
    fill(metadata, "keywords", keywords);
    let rating = first(metadata, &["XMP/xmp:Rating", "EXIF/Image/Rating"]);
    fill(metadata, "rating", rating);
    let software = first(metadata, &["XMP/xmp:CreatorTool", "PNG/Software"]);
    fill(metadata, "software", software);
    // A position in XMP, in the summary's form ("48.858367° N").
    let field = |metadata: &Metadata, name: &str| metadata.get(&format!("XMP/exif:{name}")).cloned();
    if let (Some(latitude), Some(longitude)) = (field(metadata, "GPSLatitude"), field(metadata, "GPSLongitude")) {
        let (altitude, below) = (field(metadata, "GPSAltitude"), field(metadata, "GPSAltitudeRef"));
        if let Some(position) = crate::gps::Position::from_xmp(&latitude, &longitude, altitude.as_deref(), below.as_deref()) {
            for (key, value) in position.summary() {
                fill(metadata, key, Some(value));
            }
        }
    }
    let city = first(metadata, &["XMP/photoshop:City", "IPTC/City"]);
    fill(metadata, "city", city);
    let country = first(metadata, &["XMP/photoshop:Country", "IPTC/CountryName"]);
    fill(metadata, "country", country);
    let lens = first(metadata, &["XMP/aux:Lens", "XMP/exifEX:LensModel"]);
    fill(metadata, "lens", lens);
}
fn utc(time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) { Ok(value) => value.as_secs() as i64, Err(value) => -(value.duration().as_secs() as i64) };
    let days = seconds.div_euclid(86_400); let clock = seconds.rem_euclid(86_400);
    // Gregorian civil date from Unix days, with no locale/runtime dependency.
    let z = days + 719_468; let era = z.div_euclid(146_097); let doe = z - era * 146_097;
    let yoe = (doe - doe/1460 + doe/36524 - doe/146096) / 365;
    let mut year = yoe + era * 400; let doy = doe - (365*yoe + yoe/4 - yoe/100);
    let mp = (5*doy + 2) / 153; let day = doy - (153*mp+2)/5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 }; year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", clock/3600, clock/60%60, clock%60)
}

pub(super) fn add_exif_fields(exif: &exif::Exif, metadata: &mut Metadata, expanded: bool) {
    for field in exif.fields() {
        let context = match field.tag.context() { exif::Context::Tiff => "Image", exif::Context::Exif => "Photo", exif::Context::Gps => "GPS", exif::Context::Interop => "Interop", _ => "Other" };
        let name = if field.tag.description().is_some() { field.tag.to_string() } else { format!("Unknown_0x{:04X}", field.tag.number()) };
        let prefix = match field.ifd_num.index() { 0 => format!("EXIF/{context}"), 1 => format!("EXIF/Thumbnail/{context}"), number => format!("EXIF/IFD{number}/{context}") };
        let value = match &field.value {
            exif::Value::Ascii(strings) => {
                let mut output = LimitedText { text: String::new(), limit: VALUE_LIMIT, truncated: false };
                for (index, value) in strings.iter().enumerate() {
                    if index > 0 && output.write_str("; ").is_err() { break; }
                    if write!(output, "{}", String::from_utf8_lossy(value)).is_err() { break; }
                }
                if output.truncated { output.text.push_str(" … [display truncated]"); }
                output.text.trim_matches('\0').trim().to_owned()
            }
            exif::Value::Undefined(bytes, _) if field.tag == exif::Tag::UserComment => user_comment(bytes, exif.little_endian()),
            exif::Value::Undefined(bytes, _) if bytes.len() > 128 || field.tag == exif::Tag::MakerNote => blob(bytes),
            exif::Value::Byte(bytes) if (0x9C9B..=0x9C9F).contains(&field.tag.number()) => {
                let units: Vec<_> = bytes.chunks_exact(2).take(VALUE_LIMIT/2).map(|v| u16::from_le_bytes([v[0],v[1]])).take_while(|&v| v!=0).collect();
                bounded(String::from_utf16_lossy(&units))
            }
            _ => bounded(field.display_value().with_unit(exif)),
        };
        insert(metadata, format!("{prefix}/{name}"), value);
        if expanded && field.tag.context() == exif::Context::Tiff {
            match field.tag.number() {
                700 => if let Some(bytes) = field_bytes(&field.value, exif.little_endian()) { parse_xmp(&bytes, metadata); },
                33723 => if let Some(bytes) = field_bytes(&field.value, exif.little_endian()) { parse_iptc(&bytes, metadata); },
                34377 => if let Some(bytes) = field_bytes(&field.value, exif.little_endian()) { photoshop_resources(&bytes, metadata); },
                _ => {}
            }
        }
    }
}
fn user_comment(bytes: &[u8], little_endian: bool) -> String {
    if bytes.starts_with(b"ASCII\0\0\0") { return bounded(String::from_utf8_lossy(&bytes[8..])); }
    if bytes.starts_with(b"UNICODE\0") {
        let units: Vec<_> = bytes[8..].chunks_exact(2).take(VALUE_LIMIT/2).map(|v| if little_endian {u16::from_le_bytes([v[0],v[1]])} else {u16::from_be_bytes([v[0],v[1]])}).take_while(|&v|v!=0).collect();
        return bounded(String::from_utf16_lossy(&units));
    }
    blob(bytes)
}
fn field_bytes(value: &exif::Value, little_endian: bool) -> Option<Vec<u8>> {
    match value {
        exif::Value::Byte(bytes) | exif::Value::Undefined(bytes, _) if bytes.len() <= PACKET_LIMIT => Some(bytes.clone()),
        exif::Value::Ascii(values) => values.first().filter(|bytes| bytes.len()<=PACKET_LIMIT).cloned(),
        exif::Value::Long(values) if values.len() <= PACKET_LIMIT/4 => Some(values.iter().flat_map(|&v| if little_endian {v.to_le_bytes()}else{v.to_be_bytes()}).collect()),
        _ => None,
    }
}

pub(super) fn scan_container(path: &Path, metadata: &mut Metadata) {
    let Ok(mut file) = File::open(path) else { return; };
    let mut magic = [0u8; 12]; let Ok(count) = file.read(&mut magic) else { return; };
    let _ = file.seek(SeekFrom::Start(0));
    let result = if count >= 2 && magic[..2] == [0xFF,0xD8] { scan_jpeg(&mut file,metadata) }
        else if count >= 8 && &magic[..8] == b"\x89PNG\r\n\x1a\n" { scan_png(&mut file,metadata) }
        else if count == 12 && &magic[..4] == b"RIFF" && &magic[8..12] == b"WEBP" { scan_webp(&mut file,metadata) }
        else if count >= 4 && &magic[..4] == b"8BPS" { scan_psd(&mut file,metadata) }
        else { Ok(()) };
    if let Err(error) = result { metadata.insert("Metadata/ContainerReadStatus".into(), format!("Some embedded metadata could not be read: {error}")); }
}

fn packet(file: &mut File, length: usize, used: &mut usize) -> std::io::Result<Vec<u8>> {
    if length > PACKET_LIMIT || used.saturating_add(length) > SCAN_LIMIT {
        return Err(std::io::Error::other("Embedded metadata exceeds the bounded read limit"));
    }
    *used += length; let mut bytes = vec![0u8;length]; file.read_exact(&mut bytes)?; Ok(bytes)
}
fn skip(file: &mut File, length: u64) -> std::io::Result<()> { file.seek(SeekFrom::Current(i64::try_from(length).map_err(std::io::Error::other)?))?; Ok(()) }

fn scan_jpeg(file: &mut File, metadata: &mut Metadata) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(2))?; let mut used = 0;
    for _ in 0..4096 {
        let mut marker = [0u8;2]; file.read_exact(&mut marker)?;
        if marker[0] != 0xFF { return Ok(()); }
        while marker[1] == 0xFF { file.read_exact(&mut marker[1..2])?; }
        if matches!(marker[1],0xD9|0xDA) { break; }
        if marker[1] == 0x01 || (0xD0..=0xD7).contains(&marker[1]) { continue; }
        let mut size = [0u8;2]; file.read_exact(&mut size)?;
        let length = u16::from_be_bytes(size).saturating_sub(2) as usize;
        if matches!(marker[1],0xE1|0xED|0xFE) {
            let bytes = packet(file,length,&mut used)?;
            if marker[1] == 0xE1 && bytes.starts_with(b"http://ns.adobe.com/xap/1.0/\0") { parse_xmp(&bytes[29..],metadata); }
            else if marker[1] == 0xED && bytes.starts_with(b"Photoshop 3.0\0") { photoshop_resources(&bytes[14..],metadata); }
            else if marker[1] == 0xFE { insert(metadata,"JPEG/Comment".into(),bounded(String::from_utf8_lossy(&bytes))); }
        } else { skip(file,length as u64)?; }
    }
    Ok(())
}

fn scan_psd(file: &mut File, metadata: &mut Metadata) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(26))?; let mut size=[0u8;4];file.read_exact(&mut size)?;skip(file,u32::from_be_bytes(size) as u64)?;
    file.read_exact(&mut size)?;let bytes=packet(file,u32::from_be_bytes(size) as usize,&mut 0)?;photoshop_resources(&bytes,metadata);Ok(())
}
fn photoshop_resources(bytes: &[u8], metadata: &mut Metadata) {
    let mut at=0usize;
    while at+7<=bytes.len() {
        if &bytes[at..at+4]!=b"8BIM" { break; }
        let id=u16::from_be_bytes([bytes[at+4],bytes[at+5]]);let name_length=bytes[at+6] as usize;
        let Some(name)=bytes.get(at+7..at+7+name_length) else { break; };
        let name=String::from_utf8_lossy(name);at+=6+(name_length+2)/2*2;
        let Some(size)=bytes.get(at..at+4) else { break; };let length=u32::from_be_bytes(size.try_into().unwrap()) as usize;at+=4;
        let Some(value)=bytes.get(at..at.saturating_add(length)) else { break; };
        match id {
            1028=>parse_iptc(value,metadata),1060=>parse_xmp(value,metadata),
            1058|1059=>{if let Ok(exif)=exif::Reader::new().continue_on_error(true).read_raw(value.to_vec()).or_else(|e|e.distill_partial_result(|_|{})){add_exif_fields(&exif,metadata,true);}},
            _=>insert(metadata,format!("Photoshop/Resource_0x{id:04X}"),format!("{}{}",if name.is_empty(){String::new()}else{format!("{name} · ")},blob(value))),
        }
        at=at.saturating_add((length+1)/2*2);
    }
}

fn scan_png(file: &mut File, metadata: &mut Metadata) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(8))?;let mut used=0;
    for _ in 0..4096 {
        let mut header=[0u8;8];file.read_exact(&mut header)?;let length=u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let kind=&header[4..8];if kind==b"IEND"{break;}
        if matches!(kind,b"tEXt"|b"iTXt"|b"zTXt"){
            let bytes=packet(file,length,&mut used)?;png_text(kind,&bytes,metadata);
        }else{skip(file,length as u64)?;}skip(file,4)?;
    }
    Ok(())
}
fn png_text(kind: &[u8], bytes: &[u8], metadata: &mut Metadata) {
    let Some(split)=bytes.iter().position(|&v|v==0) else{return;};let keyword=String::from_utf8_lossy(&bytes[..split]);let tail=&bytes[split+1..];
    let value=if kind==b"tEXt"{Some(tail.to_vec())}
        else if kind==b"zTXt"&&tail.first()==Some(&0){inflate(&tail[1..])}
        else if kind==b"iTXt"&&tail.len()>=2{
            let Some(language)=tail[2..].iter().position(|&v|v==0).map(|v|v+2)else{return;};
            let Some(translated)=tail[language+1..].iter().position(|&v|v==0).map(|v|v+language+1)else{return;};
            if tail[0]==0{Some(tail[translated+1..].to_vec())}else if tail[0]==1&&tail[1]==0{inflate(&tail[translated+1..])}else{None}
        }else{None};
    if let Some(value)=value{
        if keyword=="XML:com.adobe.xmp"{parse_xmp(&value,metadata);}else{insert(metadata,format!("PNG/{keyword}"),bounded(String::from_utf8_lossy(&value)));}
    }
}
fn inflate(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut output=Vec::new();flate2::read::ZlibDecoder::new(bytes).take((PACKET_LIMIT+1) as u64).read_to_end(&mut output).ok()?;
    if output.len()>PACKET_LIMIT{None}else{Some(output)}
}
fn scan_webp(file: &mut File, metadata: &mut Metadata) -> std::io::Result<()> {
    let length=file.metadata()?.len();file.seek(SeekFrom::Start(12))?;let mut used=0;
    for _ in 0..4096{
        if file.stream_position()?.saturating_add(8)>length{break;}
        let mut header=[0u8;8];file.read_exact(&mut header)?;let size=u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if &header[..4]==b"XMP "{let bytes=packet(file,size,&mut used)?;parse_xmp(&bytes,metadata);}else{skip(file,size as u64)?;}
        if size%2==1{skip(file,1)?;}
    }
    Ok(())
}

fn parse_iptc(bytes: &[u8], metadata: &mut Metadata) {
    let mut at=0usize;
    while at+5<=bytes.len(){
        if bytes[at]!=0x1C{at+=1;continue;}let record=bytes[at+1];let dataset=bytes[at+2];let size=u16::from_be_bytes([bytes[at+3],bytes[at+4]]);at+=5;
        let length=if size&0x8000==0{size as usize}else{
            let count=(size&0x7FFF) as usize;if count==0||count>4||at+count>bytes.len(){break;}let length=bytes[at..at+count].iter().fold(0usize,|n,&v|(n<<8)|v as usize);at+=count;length
        };
        let Some(value)=bytes.get(at..at.saturating_add(length))else{break;};at+=length;
        let name=iptc_name(record,dataset).map(str::to_owned).unwrap_or_else(||format!("Record{record}_Dataset{dataset}"));
        let value=if (record==1&&dataset==90)||record==2&&matches!(dataset,125|202){blob(value)}else{
            match std::str::from_utf8(value){Ok(text)=>bounded(text),Err(_)=>bounded(value.iter().map(|&v|char::from(v)).collect::<String>())}
        };
        insert(metadata,format!("IPTC/{name}"),value);
    }
}
fn iptc_name(record:u8,dataset:u8)->Option<&'static str>{
    match(record,dataset){
        (1,0)=>Some("ModelVersion"),(1,5)=>Some("Destination"),(1,20)=>Some("FileFormat"),(1,22)=>Some("FileFormatVersion"),(1,30)=>Some("ServiceIdentifier"),(1,40)=>Some("EnvelopeNumber"),(1,50)=>Some("ProductID"),(1,60)=>Some("EnvelopePriority"),(1,70)=>Some("DateSent"),(1,80)=>Some("TimeSent"),(1,90)=>Some("CodedCharacterSet"),(1,100)=>Some("UniqueObjectName"),
        (2,0)=>Some("RecordVersion"),(2,3)=>Some("ObjectTypeReference"),(2,4)=>Some("ObjectAttributeReference"),(2,5)=>Some("ObjectName"),(2,7)=>Some("EditStatus"),(2,8)=>Some("EditorialUpdate"),(2,10)=>Some("Urgency"),(2,12)=>Some("SubjectReference"),(2,15)=>Some("Category"),(2,20)=>Some("SupplementalCategory"),(2,22)=>Some("FixtureIdentifier"),(2,25)=>Some("Keywords"),(2,26)=>Some("ContentLocationCode"),(2,27)=>Some("ContentLocationName"),(2,30)=>Some("ReleaseDate"),(2,35)=>Some("ReleaseTime"),(2,37)=>Some("ExpirationDate"),(2,38)=>Some("ExpirationTime"),(2,40)=>Some("SpecialInstructions"),(2,42)=>Some("ActionAdvised"),(2,45)=>Some("ReferenceService"),(2,47)=>Some("ReferenceDate"),(2,50)=>Some("ReferenceNumber"),(2,55)=>Some("DateCreated"),(2,60)=>Some("TimeCreated"),(2,62)=>Some("DigitalCreationDate"),(2,63)=>Some("DigitalCreationTime"),(2,65)=>Some("OriginatingProgram"),(2,70)=>Some("ProgramVersion"),(2,75)=>Some("ObjectCycle"),(2,80)=>Some("Byline"),(2,85)=>Some("BylineTitle"),(2,90)=>Some("City"),(2,92)=>Some("Sublocation"),(2,95)=>Some("ProvinceState"),(2,100)=>Some("CountryCode"),(2,101)=>Some("CountryName"),(2,103)=>Some("OriginalTransmissionReference"),(2,105)=>Some("Headline"),(2,110)=>Some("Credit"),(2,115)=>Some("Source"),(2,116)=>Some("CopyrightNotice"),(2,118)=>Some("Contact"),(2,120)=>Some("CaptionAbstract"),(2,121)=>Some("WriterEditor"),(2,122)=>Some("RasterizedCaption"),(2,125)=>Some("ImageType"),(2,130)=>Some("ImageOrientation"),(2,131)=>Some("LanguageIdentifier"),(2,202)=>Some("ObjectDataPreview"),_=>None
    }
}

#[derive(Default)]
struct Element { name:String, text:String, items:usize }
fn xml_path(stack:&[Element])->String{
    stack.iter().filter(|v|!matches!(v.name.as_str(),"x:xmpmeta"|"xmpmeta"|"rdf:RDF"|"rdf:Description"|"rdf:Bag"|"rdf:Seq"|"rdf:Alt")).map(|v|v.name.as_str()).collect::<Vec<_>>().join("/")
}
fn append_text(text:&mut String,value:&str){
    let remaining=VALUE_LIMIT.saturating_sub(text.len());
    if remaining==0{return;}
    let mut boundary=remaining.min(value.len());
    while !value.is_char_boundary(boundary){boundary-=1;}
    text.push_str(&value[..boundary]);
}
/// An XMP sidecar beside the photo, read like an embedded packet. Its
/// values take precedence, as they do in Lightroom.
pub(super) fn scan_sidecar(sidecar:&Path,metadata:&mut Metadata){
    let Ok(file)=std::fs::metadata(sidecar) else {return};
    if !file.is_file()||file.len() as usize>PACKET_LIMIT{return;}
    if let Ok(bytes)=std::fs::read(sidecar){parse_xmp(&bytes,metadata);}
}

fn parse_xmp(bytes:&[u8],metadata:&mut Metadata){
    use quick_xml::events::Event;
    if bytes.len()>PACKET_LIMIT{metadata.insert("Metadata/XmpReadStatus".into(),"XMP packet exceeds the bounded read limit".into());return;}
    let mut reader=quick_xml::Reader::from_reader(bytes);reader.config_mut().trim_text(false);let mut stack:Vec<Element>=Vec::new();let mut fields=0usize;
    loop{
        match reader.read_event(){
            // An element closed in its own tag (`<exif:Flash …/>`) gets no
            // End event: it leaves the stack here. Adobe's sidecars have
            // several, and everything after one would be read under its name.
            Ok(event@(Event::Start(_)|Event::Empty(_)))=>{
                let empty=matches!(event,Event::Empty(_));
                let (Event::Start(event)|Event::Empty(event))=event else {continue};
                let mut name=String::from_utf8_lossy(event.name().as_ref()).into_owned();
                if name=="rdf:li"{if let Some(parent)=stack.last_mut(){parent.items+=1;name=format!("rdf:li[{}]",parent.items);}}
                stack.push(Element{name,text:String::new(),items:0});
                let path=xml_path(&stack);
                for attribute in event.attributes().with_checks(false).flatten(){
                    let key=String::from_utf8_lossy(attribute.key.as_ref());if key.starts_with("xmlns")||key=="rdf:about"{continue;}
                    if let Ok(value)=attribute.decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0,reader.decoder()){
                        let property=if path.is_empty(){key.into_owned()}else if key=="rdf:resource"{path.clone()}else{format!("{path}/@{key}")};
                        insert(metadata,format!("XMP/{property}"),bounded(value));fields+=1;
                    }
                }
                if empty{stack.pop();}
            },
            // Text pieces are joined untrimmed: quick-xml reports `&amp;` and
            // `&#..;` as separate GeneralRef events between them.
            Ok(Event::Text(text))=>if let Some(element)=stack.last_mut(){if let Ok(value)=text.xml10_content(){append_text(&mut element.text,&value);}},
            Ok(Event::CData(text))=>if let Some(element)=stack.last_mut(){append_text(&mut element.text,&String::from_utf8_lossy(text.as_ref()));},
            Ok(Event::GeneralRef(reference))=>if let Some(element)=stack.last_mut(){
                let resolved=match reference.resolve_char_ref(){
                    Ok(Some(character))=>character.to_string(),
                    _=>{let name=reference.decode().map(|v|v.into_owned()).unwrap_or_default();quick_xml::escape::resolve_predefined_entity(&name).map(str::to_owned).unwrap_or_else(||format!("&{name};"))}
                };
                append_text(&mut element.text,&resolved);
            },
            Ok(Event::End(_))=>{
                let path=xml_path(&stack);if let Some(element)=stack.pop(){let value=element.text.trim();if !value.is_empty()&&!path.is_empty(){insert(metadata,format!("XMP/{path}"),bounded(value));fields+=1;}}
            },
            Ok(Event::Eof)=>break,
            Err(error)=>{metadata.insert("Metadata/XmpReadStatus".into(),format!("XMP could only be partly read: {error}"));break;},_=>{}
        }
        if stack.len()>64||fields>10_000{metadata.insert("Metadata/XmpReadStatus".into(),"XMP nesting or field count exceeds the bounded read limit".into());break;}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn utc_timestamps_are_stable_and_unambiguous(){assert_eq!(utc(UNIX_EPOCH),"1970-01-01T00:00:00Z");assert_eq!(utc(UNIX_EPOCH+std::time::Duration::from_secs(1_700_000_000)),"2023-11-14T22:13:20Z");}
    #[test]fn xmp_attributes_arrays_and_languages_are_preserved(){
        let mut metadata=Metadata::new();parse_xmp(br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmp:Rating="4"><dc:subject><rdf:Bag><rdf:li>portrait</rdf:li><rdf:li>travel &amp; people</rdf:li></rdf:Bag></dc:subject><dc:title><rdf:Alt><rdf:li xml:lang="en-US">Afternoon</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>"#,&mut metadata);
        assert_eq!(metadata.get("XMP/xmp:Rating").map(String::as_str),Some("4"));assert_eq!(metadata.get("XMP/dc:subject/rdf:li[2]").map(String::as_str),Some("travel & people"));assert_eq!(metadata.get("XMP/dc:title/rdf:li[1]/@xml:lang").map(String::as_str),Some("en-US"));
    }
    #[test]fn fields_after_an_element_closed_in_its_own_tag_keep_their_names(){
        // As Lightroom writes a sidecar, with the position this program adds
        // in a description of its own at the end.
        let mut metadata=Metadata::new();parse_xmp(br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:exif="http://ns.adobe.com/exif/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:stEvt="http://ns.adobe.com/xap/1.0/sType/ResourceEvent#" xmp:Rating="4"><exif:Flash exif:Fired="False" exif:RedEyeMode="False"/><xmpMM:History><rdf:Seq><rdf:li stEvt:action="saved" stEvt:changed="/metadata"/></rdf:Seq></xmpMM:History><dc:subject><rdf:Bag><rdf:li>beach</rdf:li></rdf:Bag></dc:subject></rdf:Description><rdf:Description rdf:about="" xmlns:exif="http://ns.adobe.com/exif/1.0/" exif:GPSLatitude="10,30.000000S" exif:GPSLongitude="20,15.000000E"/></rdf:RDF></x:xmpmeta>"#,&mut metadata);
        assert_eq!(metadata.get("XMP/exif:Flash/@exif:RedEyeMode").map(String::as_str),Some("False"));
        assert_eq!(metadata.get("XMP/xmpMM:History/rdf:li[1]/@stEvt:action").map(String::as_str),Some("saved"));
        assert_eq!(metadata.get("XMP/dc:subject/rdf:li[1]").map(String::as_str),Some("beach"));
        assert_eq!(metadata.get("XMP/exif:GPSLatitude").map(String::as_str),Some("10,30.000000S"));
        assert_eq!(metadata.get("XMP/exif:GPSLongitude").map(String::as_str),Some("20,15.000000E"));
        summarize_embedded(&mut metadata);
        assert_eq!(metadata.get("latitude").map(String::as_str),Some("10.500000° S"));
        assert_eq!(metadata.get("keywords").map(String::as_str),Some("beach"));
    }
    #[test]fn byte_counts_are_grouped(){assert_eq!(grouped(0),"0");assert_eq!(grouped(999),"999");assert_eq!(grouped(1_000),"1,000");assert_eq!(grouped(12_345_678),"12,345,678");}
    #[test]fn embedded_xmp_and_iptc_fill_only_empty_summary_rows(){
        let mut metadata=Metadata::from([
            ("XMP/dc:title/rdf:li[1]".to_string(),"Afternoon".to_string()),
            ("XMP/dc:title/rdf:li[1]/@xml:lang".into(),"en-US".into()),
            ("XMP/dc:subject/rdf:li[1]".into(),"portrait".into()),
            ("XMP/dc:subject/rdf:li[2]".into(),"travel".into()),
            ("IPTC/Byline".into(),"IPTC author".into()),
            ("artist".into(),"EXIF artist".into()),
            ("XMP/xmp:Rating".into(),"4".into()),
        ]);
        summarize_embedded(&mut metadata);
        assert_eq!(metadata["title"],"Afternoon");
        assert_eq!(metadata["keywords"],"portrait, travel");
        assert_eq!(metadata["artist"],"EXIF artist");
        assert_eq!(metadata["rating"],"4");
        assert!(!metadata.contains_key("description"));
    }
    #[test]fn iptc_repeated_keywords_and_unknown_datasets_survive(){
        let mut data=Vec::new();for(dataset,value)in[(25,b"portrait".as_slice()),(25,b"travel".as_slice()),(250,b"custom value".as_slice())]{data.extend_from_slice(&[0x1C,2,dataset]);data.extend_from_slice(&(value.len() as u16).to_be_bytes());data.extend_from_slice(value);}
        let mut metadata=Metadata::new();parse_iptc(&data,&mut metadata);assert_eq!(metadata.get("IPTC/Keywords").map(String::as_str),Some("portrait"));assert_eq!(metadata.get("IPTC/Keywords[2]").map(String::as_str),Some("travel"));assert_eq!(metadata.get("IPTC/Record2_Dataset250").map(String::as_str),Some("custom value"));
    }
    #[test]fn opaque_exif_is_bounded_and_unknown_gps_fields_are_retained(){
        let fields=[exif::Field{tag:exif::Tag::GPSLatitudeRef,ifd_num:exif::In::PRIMARY,value:exif::Value::Ascii(vec![b"N".to_vec()])},exif::Field{tag:exif::Tag(exif::Context::Tiff,0xC4A5),ifd_num:exif::In::PRIMARY,value:exif::Value::Short(vec![42])},exif::Field{tag:exif::Tag::MakerNote,ifd_num:exif::In::PRIMARY,value:exif::Value::Undefined(vec![7;65_536],0)}];
        let mut writer=exif::experimental::Writer::new();for field in &fields{writer.push_field(field);}let mut bytes=std::io::Cursor::new(Vec::new());writer.write(&mut bytes,true).unwrap();let exif=exif::Reader::new().read_raw(bytes.into_inner()).unwrap();let mut metadata=Metadata::new();add_exif_fields(&exif,&mut metadata,false);
        assert_eq!(metadata.get("EXIF/GPS/GPSLatitudeRef").map(String::as_str),Some("N"));assert_eq!(metadata.get("EXIF/Image/Unknown_0xC4A5").map(String::as_str),Some("42"));let maker=&metadata["EXIF/Photo/MakerNote"];assert!(maker.contains("65536 bytes"));assert!(maker.len()<200);
    }
    #[test]fn xmp_and_sidecar_gps_positions_fill_the_summary(){
        let rows=|latitude:&str,longitude:&str|crate::gps::Position::from_xmp(latitude,longitude,None,None).map(|p|p.summary());
        assert_eq!(rows("48,51.502N","21,56,33.36W"),Some(vec![("latitude","48.858367° N".to_owned()),("longitude","21.942600° W".to_owned())]));
        assert_eq!(rows("48,51.502E","21,56,33.36W"),None);
        let dir=std::env::temp_dir().join(format!("photo-desk-sidecar-{}",std::process::id()));std::fs::create_dir_all(&dir).unwrap();
        let sidecar=dir.join("DSC_1.xmp");
        std::fs::write(&sidecar,br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:exif="http://ns.adobe.com/exif/1.0/" exif:GPSLatitude="64,8.796N" exif:GPSLongitude="21,56.556W"/></rdf:RDF></x:xmpmeta>"#).unwrap();
        let mut metadata=Metadata::new();scan_sidecar(&sidecar,&mut metadata);summarize_embedded(&mut metadata);
        assert_eq!(metadata.get("latitude").map(String::as_str),Some("64.146600° N"));
        assert_eq!(metadata.get("longitude").map(String::as_str),Some("21.942600° W"));
        let _=std::fs::remove_dir_all(dir);
    }
}
