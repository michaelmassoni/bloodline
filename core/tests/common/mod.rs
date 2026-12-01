//! The invented fixture family shared by the relationship and layout tests.
#![allow(dead_code)]

use std::collections::BTreeMap;

use bloodline_core::edit::{Clock, Editor, IdSource};
use bloodline_core::model::{Gender, Id, ParentKind, PartnershipKind, Timestamp};
use bloodline_core::relationship::Relations;

pub struct Family {
    pub e: Editor,
    pub ids: BTreeMap<&'static str, Id>,
}

impl Family {
    pub fn new() -> Self {
        let (e, _) = Editor::new_tree(
            "Fixture",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        Self {
            e,
            ids: BTreeMap::new(),
        }
    }

    /// Adds a person. Gender: 'f', 'm' or '?'. `born` is an EDTF date or "".
    pub fn person(&mut self, name: &'static str, gender: char, born: &str) -> &mut Self {
        let g = match gender {
            'f' => Some(Gender::Female),
            'm' => Some(Gender::Male),
            _ => None,
        };
        let id = self.e.add_person(g).unwrap();
        let mut p = self.e.tree().people[&id].clone();
        p.name.given = name.into();
        if !born.is_empty() {
            p.birth.date = Some(born.parse().unwrap());
        }
        self.e.update_person(id, p).unwrap();
        self.ids.insert(name, id);
        self
    }

    pub fn id(&self, name: &str) -> Id {
        self.ids[name]
    }

    pub fn parents(
        &mut self,
        child: &str,
        parents: &[&str],
        kind: ParentKind,
        rank: u8,
    ) -> &mut Self {
        let ps = parents.iter().map(|p| self.id(p)).collect();
        self.e
            .set_parents(self.id(child), rank, ps, kind, String::new())
            .unwrap();
        self
    }

    pub fn kids(&mut self, parents: &[&str], kids: &[&str]) -> &mut Self {
        for k in kids {
            self.parents(k, parents, ParentKind::Biological, 1);
        }
        self
    }

    pub fn couple(
        &mut self,
        a: &str,
        b: &str,
        current: bool,
        kind: Option<PartnershipKind>,
    ) -> &mut Self {
        let id = self
            .e
            .link_partners(self.id(a), self.id(b), current)
            .unwrap();
        let mut p = self.e.tree().partnerships[&id].clone();
        p.kind = kind;
        self.e.update_partnership(id, p).unwrap();
        self
    }

    pub fn label(&self, focus: &str, target: &str) -> String {
        Relations::new(self.e.tree(), self.id(focus)).describe(self.id(target))
    }
}

pub const M: Option<PartnershipKind> = Some(PartnershipKind::Married);

pub fn fixture() -> Family {
    let mut f = Family::new();
    for (name, g, born) in [
        ("Gus", 'm', ""),
        ("Gwen", 'f', ""),
        ("Al", 'm', ""),
        ("Betty", 'f', ""),
        ("Olive", 'f', ""),
        ("Greta", 'f', ""),
        ("Gil", 'm', ""),
        ("Gina", 'f', ""),
        ("Don", 'm', ""),
        ("Mary", 'f', ""),
        ("Erin", 'f', ""),
        ("Ann", 'f', ""),
        ("Ulf", 'm', ""),
        ("Cara", 'f', ""),
        ("Cora", 'f', ""),
        ("Cody", 'm', ""),
        ("Hal", 'm', ""),
        ("Me", 'f', "1990-05-05"),
        ("Tom", 'm', "1990-05-05"),
        ("Sue", 'f', "1985"),
        ("Sam", 'm', ""),
        ("Sara", 'f', ""),
        ("Nia", 'f', ""),
        ("Nix", '?', ""),
        ("Nora", 'f', ""),
        ("Hattie", 'f', ""),
        ("Hugo", 'm', ""),
        ("Pat", 'f', ""),
        ("Pam", 'f', ""),
        ("Pia", 'f', ""),
        ("Bert", 'm', ""),
        ("Xena", 'f', ""),
        ("Stan", 'm', ""),
        ("Yuri", 'm', ""),
        ("Vera", 'f', ""),
        ("Val", 'm', ""),
        ("Kim", 'f', ""),
        ("Ken", 'm', ""),
        ("Gabe", 'm', ""),
        ("Gia", 'f', ""),
        ("Ari", 'm', ""),
        ("Fay", 'f', ""),
        ("Gail", 'f', ""),
        ("Uma", 'f', ""),
        ("Pip", '?', ""),
        ("Una", 'f', ""),
    ] {
        f.person(name, g, born);
    }
    f.kids(&["Gus", "Gwen"], &["Al", "Greta"])
        .kids(&["Al", "Betty"], &["Don", "Ann"])
        .kids(&["Al", "Olive"], &["Hal"])
        .kids(&["Greta"], &["Gil"])
        .kids(&["Gil"], &["Gina"])
        .kids(&["Don", "Mary"], &["Me", "Tom", "Sue"])
        .kids(&["Don", "Erin"], &["Hattie"])
        .kids(&["Ann", "Ulf"], &["Cara"])
        .kids(&["Cara", "Cora"], &["Cody"])
        .kids(&["Sue", "Sam"], &["Nia", "Nix"])
        .kids(&["Sara"], &["Sam"])
        .kids(&["Una"], &["Ulf"])
        .kids(&["Nia"], &["Nora"])
        .kids(&["Pat"], &["Hugo", "Bert", "Pip"])
        .kids(&["Pam"], &["Pia"])
        .kids(&["Hugo", "Xena"], &["Stan"])
        .kids(&["Yuri", "Vera"], &["Val"])
        .kids(&["Me", "Hugo"], &["Kim"])
        .kids(&["Kim", "Ken"], &["Gabe"])
        .kids(&["Gabe"], &["Gia"])
        .parents("Ari", &["Hugo", "Me"], ParentKind::Adopted, 1)
        .parents("Fay", &["Me"], ParentKind::Foster, 1)
        .parents("Me", &["Gail"], ParentKind::Godparent, 2)
        .parents("Pat", &["Pam"], ParentKind::Biological, 1); // Pam is Pat's mother
    f.couple("Gus", "Gwen", true, M)
        .couple("Al", "Betty", true, M)
        .couple("Don", "Mary", true, M)
        .couple("Don", "Erin", false, Some(PartnershipKind::Divorced))
        .couple("Ann", "Ulf", true, M)
        .couple("Cara", "Cora", true, M)
        .couple("Sue", "Sam", true, M)
        .couple("Me", "Hugo", true, M)
        .couple("Hugo", "Xena", false, None)
        .couple("Xena", "Yuri", true, None)
        .couple("Kim", "Ken", true, M);
    let mut s = f.e.tree().settings.clone();
    s.me = Some(f.id("Me"));
    f.e.update_settings(s).unwrap();
    f
}
