//! Small, untrusted XML documents. Keep element boundaries, never process a DTD,
//! expand references, follow links or interpret embedded markup.
use quick_xml::{Reader, events::Event};

#[derive(Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    text: String,
}

impl Element {
    pub fn leaf(&self) -> Option<&str> {
        self.children.is_empty().then(|| self.text.trim())
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 128 * 1024 {
            return None;
        }
        let mut reader = Reader::from_str(std::str::from_utf8(bytes).ok()?.trim_start_matches('\u{feff}'));
        reader.config_mut().expand_empty_elements = true;
        let mut stack = vec![Self::default()];
        for _ in 0..8192 {
            match reader.read_event().ok()? {
                Event::Start(tag) if stack.len() <= 16 => {
                    let mut node = Self { name: tag.name().as_ref().to_owned(), ..Self::default() };
                    for attr in tag.attributes() {
                        if node.attributes.len() >= 16 {
                            return None;
                        }
                        let attr = attr.ok()?;
                        node.attributes.push((attr.key.as_ref().to_owned(), attr.value.into_owned()));
                    }
                    stack.push(node);
                }
                Event::End(_) => {
                    let node = stack.pop()?;
                    stack.last_mut()?.children.push(node);
                }
                Event::Text(t) => stack.last_mut()?.text.push_str(&t),
                Event::GeneralRef(name) => {
                    let text = &mut stack.last_mut()?.text;
                    text.push('&');
                    text.push_str(&name);
                    text.push(';');
                }
                Event::Comment(_) => {}
                Event::Decl(_) if stack.len() == 1 && stack[0].children.is_empty() => {}
                Event::Eof if stack.len() == 1 => {
                    let mut root = stack.pop()?;
                    if root.children.len() == 1 && root.text.trim().is_empty() {
                        return root.children.pop();
                    }
                    return None;
                }
                _ => return None,
            }
        }
        None
    }
}
