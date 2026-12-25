/// Historical 1936 sovereign country mapping from CShapes 2.0 Gleditsch-Ward codes.
#[derive(Debug, Clone, Copy)]
pub struct CountryDef {
    pub tag: &'static str,
    pub name: &'static str,
    pub color: [u8; 3],
    pub is_major: bool,
}

const fn c(tag: &'static str, name: &'static str, color: [u8; 3], is_major: bool) -> CountryDef {
    CountryDef {
        tag,
        name,
        color,
        is_major,
    }
}

/// Maps a CShapes 2.0 `gwcode` active on 1936-01-01 to its owning 1936 country tag.
/// Colonial territories and dependencies are grouped under their sovereign power
/// (e.g. British India/Africa -> `ENG`, French West Africa/Indochina -> `FRA`, Korea/Taiwan -> `JAP`).
pub fn resolve_gwcode_1936(gwcode: i32, raw_name: &str) -> CountryDef {
    match gwcode {
        // Great Powers
        2 | 3 | 4 | 6 | 840 => c("USA", "United States", [72, 114, 178], true),
        200 | 31 | 51 | 52 | 53 | 80 | 110 | 338 | 352 | 420 | 451 | 452 | 462 | 472 | 475
        | 500 | 501 | 510 | 511 | 521 | 551 | 552 | 553 | 570 | 571 | 572 | 590 | 625 | 651
        | 663 | 665 | 694 | 696 | 698 | 750 | 780 | 781 | 821 | 822 | 823 | 824 | 827 | 835
        | 940 | 950 => c("ENG", "United Kingdom", [198, 92, 96], true),
        220 | 65 | 66 | 120 | 432 | 433 | 434 | 435 | 436 | 437 | 438 | 461 | 471 | 481 | 482
        | 483 | 484 | 522 | 580 | 585 | 600 | 615 | 616 | 652 | 660 | 811 | 812 | 815 | 930
        | 960 | 1201 => c("FRA", "France", [58, 96, 172], true),
        255 => c("GER", "Germany", [104, 108, 112], true),
        325 | 531 | 620 | 5200 => c("ITA", "Italy", [92, 146, 92], true),
        365 => c("SOV", "Soviet Union", [156, 52, 48], true),
        740 | 713 | 730 | 7351 => c("JAP", "Japan", [214, 168, 146], true),

        // British Dominions
        20 | 21 => c("CAN", "Canada", [176, 84, 72], false),
        560 | 565 => c("SAF", "South Africa", [204, 142, 96], false),
        900 | 911 | 912 => c("AST", "Australia", [202, 134, 112], false),
        920 => c("NZL", "New Zealand", [122, 152, 146], false),

        // European colonial powers
        210 | 115 | 850 => c("HOL", "Netherlands", [218, 138, 62], false),
        211 | 490 | 515 => c("BEL", "Belgium", [212, 188, 92], false),
        235 | 402 | 404 | 540 | 541 | 860 => c("POR", "Portugal", [72, 136, 94], false),
        230 | 411 | 602 | 610 => c("SPR", "Spain", [222, 198, 86], false),
        390 | 395 => c("DEN", "Denmark", [174, 118, 108], false),

        // Europe
        205 => c("IRE", "Ireland", [102, 168, 102], false),
        212 => c("LUX", "Luxembourg", [120, 178, 188], false),
        225 => c("SWI", "Switzerland", [206, 72, 72], false),
        290 => c("POL", "Poland", [204, 138, 146], false),
        291 => c("DNZ", "Danzig", [218, 176, 128], false),
        305 => c("AUS", "Austria", [216, 206, 196], false),
        310 => c("HUN", "Hungary", [178, 102, 72], false),
        315 => c("CZE", "Czechoslovakia", [78, 156, 168], false),
        339 => c("ALB", "Albania", [148, 68, 98], false),
        345 => c("YUG", "Yugoslavia", [98, 116, 168], false),
        350 => c("GRE", "Greece", [112, 164, 212], false),
        355 => c("BUL", "Bulgaria", [116, 148, 92], false),
        360 => c("ROM", "Romania", [218, 188, 72], false),
        366 => c("EST", "Estonia", [108, 148, 168], false),
        367 => c("LAT", "Latvia", [156, 86, 86], false),
        368 => c("LIT", "Lithuania", [158, 164, 92], false),
        375 => c("FIN", "Finland", [198, 208, 224], false),
        380 => c("SWE", "Sweden", [78, 132, 186], false),
        385 => c("NOR", "Norway", [146, 118, 142], false),

        // Middle East & Africa (independent)
        450 => c("LIB", "Liberia", [168, 148, 112], false),
        530 => c("ETH", "Ethiopia", [148, 172, 106], false),
        630 => c("PER", "Iran", [118, 168, 128], false),
        640 => c("TUR", "Turkey", [156, 176, 126], false),
        645 => c("IRQ", "Iraq", [186, 168, 118], false),
        670 => c("SAU", "Saudi Arabia", [196, 182, 122], false),
        678 => c("YEM", "Yemen", [164, 142, 104], false),
        700 => c("AFG", "Afghanistan", [132, 152, 116], false),

        // Asia
        710 => c("CHI", "China", [224, 198, 92], false),
        711 => c("TIB", "Tibet", [192, 164, 112], false),
        712 => c("MON", "Mongolia", [188, 152, 104], false),
        760 => c("BHU", "Bhutan", [204, 152, 92], false),
        790 => c("NEP", "Nepal", [164, 118, 128], false),
        800 => c("SIA", "Siam", [132, 118, 178], false),

        // Americas
        40 => c("CUB", "Cuba", [128, 164, 146], false),
        41 => c("HAI", "Haiti", [152, 128, 168], false),
        42 => c("DOM", "Dominican Republic", [186, 136, 112], false),
        70 => c("MEX", "Mexico", [112, 168, 106], false),
        90 => c("GUA", "Guatemala", [128, 158, 132], false),
        91 => c("HON", "Honduras", [148, 178, 142], false),
        92 => c("ELS", "El Salvador", [162, 148, 124], false),
        93 => c("NIC", "Nicaragua", [118, 162, 154], false),
        94 => c("COS", "Costa Rica", [146, 148, 178], false),
        95 => c("PAN", "Panama", [176, 162, 136], false),
        100 => c("COL", "Colombia", [214, 188, 96], false),
        101 => c("VEN", "Venezuela", [164, 176, 118], false),
        130 => c("ECU", "Ecuador", [198, 174, 102], false),
        135 => c("PRU", "Peru", [194, 118, 108], false),
        140 => c("BRA", "Brazil", [98, 166, 98], false),
        145 => c("BOL", "Bolivia", [162, 168, 104], false),
        150 => c("PAR", "Paraguay", [126, 148, 178], false),
        155 => c("CHL", "Chile", [176, 112, 92], false),
        160 => c("ARG", "Argentina", [128, 168, 206], false),
        165 => c("URU", "Uruguay", [142, 186, 204], false),

        other => {
            tracing::warn!(
                gwcode = other,
                name = raw_name,
                "unmapped CShapes gwcode; assigning to NEI"
            );
            c("ZZZ", "Unassigned", [150, 150, 150], false)
        }
    }
}

/// Fallback sovereign definition for territories absent from CShapes (e.g. Greenland).
pub fn denmark_greenland_def() -> CountryDef {
    c("DEN", "Denmark", [174, 118, 108], false)
}

/// Manchukuo (established 1932), carved out of CShapes `gwcode = 710` (China).
pub fn manchukuo_def() -> CountryDef {
    c("MAN", "Manchukuo", [220, 148, 76], false)
}

/// Mengjiang / Inner Mongolian autonomous border region, carved out of CShapes `gwcode = 710`.
pub fn mengjiang_def() -> CountryDef {
    c("MEN", "Mengjiang", [138, 174, 146], false)
}

/// Sinkiang (Xinjiang) clique under Sheng Shicai, carved out of `gwcode = 710`.
pub fn sinkiang_def() -> CountryDef {
    c("SIK", "Sinkiang", [112, 154, 114], false)
}

/// Xibei San Ma (Ma clique: Qinghai, Gansu, Ningxia), carved out of `gwcode = 710`.
pub fn xibei_san_ma_def() -> CountryDef {
    c("XSM", "Xibei San Ma", [94, 132, 168], false)
}

/// Shanxi clique under Yan Xishan, carved out of `gwcode = 710`.
pub fn shanxi_def() -> CountryDef {
    c("SHX", "Shanxi", [154, 118, 148], false)
}

/// Communist China (Yan'an / Shaan-Gan-Ning Soviet base area), carved out of `gwcode = 710`.
pub fn prc_def() -> CountryDef {
    c("PRC", "Communist China", [196, 62, 54], false)
}

/// Yunnan clique under Long Yun, carved out of `gwcode = 710`.
pub fn yunnan_def() -> CountryDef {
    c("YUN", "Yunnan", [108, 148, 96], false)
}

/// Guangxi clique (Liangguang: Guangxi & Guangdong), carved out of `gwcode = 710`.
pub fn guangxi_def() -> CountryDef {
    c("GXC", "Guangxi Clique", [92, 168, 154], false)
}

/// Returns true if `gwcode` represents the metropolitan homeland (for capital assignment).
pub fn is_metropolitan_gwcode(gwcode: i32) -> bool {
    matches!(
        gwcode,
        2 | 20
            | 40
            | 41
            | 42
            | 70
            | 90
            | 91
            | 92
            | 93
            | 94
            | 95
            | 100
            | 101
            | 130
            | 135
            | 140
            | 145
            | 150
            | 155
            | 160
            | 165
            | 200
            | 205
            | 210
            | 211
            | 212
            | 220
            | 225
            | 230
            | 235
            | 255
            | 290
            | 291
            | 305
            | 310
            | 315
            | 325
            | 339
            | 345
            | 350
            | 355
            | 360
            | 365
            | 366
            | 367
            | 368
            | 375
            | 380
            | 385
            | 390
            | 450
            | 530
            | 560
            | 630
            | 640
            | 645
            | 670
            | 678
            | 700
            | 710
            | 711
            | 712
            | 740
            | 760
            | 790
            | 800
            | 900
            | 920
    )
}
