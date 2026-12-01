//! Relationship labels on the invented fixture family (tests/common), covering every row of
//! `docs/relationships.md`.

mod common;

use common::fixture;

#[test]
fn labels_from_me() {
    let f = fixture();
    let expect = [
        ("Me", "you"),
        ("Don", "father"),
        ("Mary", "mother"),
        ("Al", "grandfather"),
        ("Betty", "grandmother"),
        ("Gus", "great-grandfather"),
        ("Ann", "aunt"),
        ("Hal", "half-uncle"),
        ("Greta", "great-aunt"),
        ("Sue", "sister"),
        ("Tom", "twin brother"),
        ("Hattie", "half-sister"),
        ("Cara", "first cousin"),
        ("Cody", "first cousin once removed"),
        ("Gil", "first cousin once removed"),
        ("Gina", "second cousin"),
        ("Ulf", "uncle by marriage"),
        ("Hugo", "husband"),
        ("Pat", "mother-in-law"),
        ("Bert", "brother-in-law"),
        ("Pip", "sibling-in-law"),
        ("Stan", "stepson"),
        ("Kim", "daughter"),
        ("Ken", "son-in-law"),
        ("Gabe", "grandson"),
        ("Gia", "great-granddaughter"),
        ("Sam", "brother-in-law"),
        ("Nia", "niece"),
        ("Nix", "sibling's child"),
        ("Nora", "grandniece"),
        ("Ari", "son"),
        ("Fay", "foster daughter"),
        ("Gail", "godmother"),
        ("Cora", "first cousin's wife"),
        ("Erin", "father's ex-wife"),
        ("Pam", "husband's grandmother"),
        ("Pia", "husband's aunt"),
        ("Sara", "sister's husband's mother"),
        ("Una", "aunt's husband's mother"),
        ("Xena", "husband's ex-partner"),
        ("Uma", "not related"),
    ];
    let mut wrong = Vec::new();
    for (who, want) in expect {
        let got = f.label("Me", who);
        if got != want {
            wrong.push(format!("{who}: got {got:?}, want {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn labels_from_other_people() {
    let f = fixture();
    for (focus, who, want) in [
        ("Kim", "Gus", "great-great-grandfather"),
        ("Kim", "Ari", "brother"),
        ("Kim", "Stan", "half-brother"),
        ("Stan", "Me", "stepmother"),
        ("Stan", "Xena", "mother"),
        ("Stan", "Yuri", "stepfather"),
        ("Stan", "Val", "stepbrother"),
        ("Fay", "Me", "foster mother"),
        ("Gina", "Me", "second cousin"),
        ("Gia", "Gus", "4× great-grandfather"),
        ("Gus", "Gia", "4× great-granddaughter"),
        ("Cody", "Me", "first cousin once removed"),
        ("Nora", "Me", "great-aunt"),
        ("Hal", "Me", "half-niece"),
        ("Cody", "Gus", "great-great-grandfather"),
    ] {
        assert_eq!(f.label(focus, who), want, "{who} from {focus}'s view");
    }
}
