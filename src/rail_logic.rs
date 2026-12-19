//! Pure navigation and widget-to-script mapping. No game pointers are dereferenced here.
pub(super) const INSERT: usize = 5;
pub(super) const STOCK: [u32; 9] = [
    0xe7913dff, 0x5d55644f, 0xaa9ab86b, 0xea2dc0a6, 0x5ac72e15, 0x5f85416a, 0x94e0b353, 0x59c9a33c,
    0xc61e6e16,
];

#[derive(Default, Clone, Copy)]
pub(super) struct Toolbar {
    pub stock: [usize; 9],
    pub extra: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Collector,
    Stock(i32),
    Other,
}

impl Toolbar {
    // Only for MAP_MENU / FilterToolbarItem after a verified insertion.
    pub fn physical(self, index: i32) -> Destination {
        let Ok(i) = usize::try_from(index) else {
            return Destination::Other;
        };
        if self.extra == 0 || i > self.stock.len() {
            return Destination::Other;
        }
        if i == INSERT {
            Destination::Collector
        } else {
            Destination::Stock(index - i32::from(i > INSERT))
        }
    }

    // Widget identity takes priority. Some stock events already carry
    // their original logical index.
    pub fn resolve(self, widget: usize, event: i32) -> Destination {
        if self.extra == 0 || widget == 0 {
            return Destination::Other;
        }
        if widget == self.extra {
            return Destination::Collector;
        }
        let Some(i) = self.stock.iter().position(|&w| w == widget) else {
            return Destination::Other;
        };
        let physical = i + usize::from(i >= INSERT);
        if event == physical as i32 || event == i as i32 {
            Destination::Stock(i as i32)
        } else {
            Destination::Other
        }
    }

    pub fn extended(stock: [usize; 9], after: [usize; 10]) -> Option<Self> {
        let extra = after[INSERT];
        if extra == 0 || stock.contains(&extra) || stock.contains(&0) {
            return None;
        }
        if stock
            .iter()
            .enumerate()
            .any(|(i, &w)| stock[..i].contains(&w) || after[i + usize::from(i >= INSERT)] != w)
        {
            return None;
        }
        Some(Self { stock, extra })
    }
}

#[derive(Debug, Clone)]
pub struct Row {
    pub icon: [u16; 4],
    pub label: String,
    pub has_children: bool,
    pub world: Option<[f32; 3]>,
}

pub type Page = (String, Vec<Row>);
pub type Catalog = fn(&[usize]) -> Page;

#[derive(Default)]
pub(super) struct Menu {
    pub current: Page,
    pub path: Vec<usize>,
    pub index: usize,
    pub in_list: bool,
}

impl Menu {
    pub fn open(&mut self, catalogue: Catalog) {
        self.path.clear();
        self.index = 0;
        self.in_list = false;
        self.current = catalogue(&[]);
    }
    // A native list can preselect its first row before the toolbar hands it
    // navigation. Wait for drill-in, vertical navigation or explicit selection.
    pub fn focus(&mut self, i: i32) -> bool {
        if !self.in_list || i < 0 || i as usize >= self.current.1.len() {
            return false;
        }
        self.index = i as usize;
        true
    }
    pub fn activate(&mut self, catalogue: Catalog) -> Change {
        let Some(row) = self.current.1.get(self.index) else {
            return Change::Ignore;
        };
        if self.path.as_slice() == [crate::settings::INDEX] {
            if !crate::settings::toggle(self.index) {
                return Change::Ignore;
            }
            self.current = catalogue(&self.path);
            Change::Page
        } else if row.has_children {
            self.path.push(self.index);
            let page = catalogue(&self.path);
            if page.1.is_empty() {
                self.path.pop();
                return Change::Ignore;
            }
            self.current = page;
            self.index = 0;
            Change::Page
        } else if let Some([x, y, _]) = row.world
            && x.is_finite()
            && y.is_finite()
        {
            Change::Waypoint(x, y)
        } else {
            Change::Ignore
        }
    }
    pub fn back(&mut self, catalogue: Catalog) -> bool {
        let Some(i) = self.path.pop() else {
            self.in_list = false;
            return false;
        };
        self.current = catalogue(&self.path);
        self.index = i.min(self.current.1.len().saturating_sub(1));
        self.in_list = true;
        true
    }
}
#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Ignore,
    Page,
    Waypoint(f32, f32),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes_both_directions_without_double_correction() {
        let stock = [11, 12, 13, 14, 15, 16, 17, 18, 19];
        let after = [11, 12, 13, 14, 15, 77, 16, 17, 18, 19];
        let t = Toolbar::extended(stock, after).unwrap();
        for (physical, &widget) in after
            .iter()
            .enumerate()
            .chain(after.iter().enumerate().rev())
        {
            let logical = stock
                .iter()
                .position(|&v| v == widget)
                .map(|i| Destination::Stock(i as i32))
                .unwrap_or(Destination::Collector);
            assert_eq!(t.resolve(widget, physical as i32), logical);
            if let Destination::Stock(i) = logical {
                assert_eq!(t.resolve(widget, i), logical)
            }
        }
        assert_eq!(t.resolve(101, 6), Destination::Other);
        assert_eq!(t.resolve(16, -1), Destination::Other);
        assert_eq!(Toolbar::default().resolve(16, 6), Destination::Other);
    }
    #[test]
    fn physical_slots_need_an_installed_rail_and_valid_position() {
        assert_eq!(Toolbar::default().physical(5), Destination::Other);
        let t = Toolbar::extended([1, 2, 3, 4, 5, 6, 7, 8, 9], [1, 2, 3, 4, 5, 10, 6, 7, 8, 9])
            .unwrap();
        assert_eq!(t.physical(5), Destination::Collector);
        assert_eq!(t.physical(6), Destination::Stock(5));
        assert_eq!(t.resolve(6, 5), Destination::Stock(5));
        for invalid in [i32::MIN, -1, 10, i32::MAX] {
            assert_eq!(t.physical(invalid), Destination::Other);
        }
    }
    #[test]
    fn rejects_missing_or_permuted_children() {
        let s = [1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert!(Toolbar::extended(s, [1, 2, 3, 4, 5, 5, 6, 7, 8, 9]).is_none());
        assert!(Toolbar::extended(s, [1, 2, 3, 4, 5, 10, 7, 6, 8, 9]).is_none());
    }
    fn catalog(path: &[usize]) -> Page {
        let group = |name: &str| Row {
            icon: [0; 4],
            label: name.to_owned(),
            has_children: true,
            world: None,
        };
        let leaf = Row {
            icon: [0; 4],
            label: "Card 1".into(),
            has_children: false,
            world: Some([10.0, -11.0, 12.0]),
        };
        let rows = match path {
            [] => vec![group("Cards"), group("Treasure")],
            [0] => vec![group("Corkers"), group("Flamingos")],
            [0, 1] => vec![leaf],
            _ => vec![],
        };
        (String::new(), rows)
    }
    #[test]
    fn drilling_and_back_preserve_the_correct_parent() {
        let mut m = Menu::default();
        m.open(catalog);
        assert!(!m.focus(1));
        assert!(!m.in_list);
        assert_eq!(m.index, 0);
        m.in_list = true;
        assert!(!m.focus(-1));
        assert!(!m.focus(2));
        assert!(m.focus(0));
        assert_eq!(m.activate(catalog), Change::Page);
        assert!(m.focus(1));
        assert_eq!(m.activate(catalog), Change::Page);
        assert_eq!(m.activate(catalog), Change::Waypoint(10.0, -11.0));
        assert!(m.back(catalog));
        assert_eq!(m.index, 1);
        assert!(m.back(catalog));
        assert_eq!(m.index, 0);
        assert!(!m.back(catalog));
        assert!(!m.in_list);
    }
}
