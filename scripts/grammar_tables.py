"""Curated overview tables for selected grammar topics.

Only topics where a table makes the pattern much easier to see get an entry.
Each table: {"title": str, "headers": [str], "rows": [[str, ...]]}.
"""

TABLES = {
    "personalpronomen": [
        {
            "title": "Personal pronouns in the nominative",
            "headers": ["Person", "Singular", "Plural"],
            "rows": [
                ["1st – I / we", "ich", "wir"],
                ["2nd informal – you", "du", "ihr"],
                ["3rd – he / she / it / they", "er / sie / es", "sie"],
                ["2nd polite – you", "Sie", "Sie"],
            ],
        },
    ],
    "personalpronomen-akk-dat": [
        {
            "title": "Accusative and dative personal pronouns",
            "headers": ["Nominative", "Accusative", "Dative"],
            "rows": [
                ["ich", "mich", "mir"],
                ["du", "dich", "dir"],
                ["er", "ihn", "ihm"],
                ["sie", "sie", "ihr"],
                ["es", "es", "ihm"],
                ["wir", "uns", "uns"],
                ["ihr", "euch", "euch"],
                ["sie", "sie", "ihnen"],
                ["Sie", "Sie", "Ihnen"],
            ],
        },
    ],
    "praesens-endungen": [
        {
            "title": "Present tense endings",
            "headers": ["Person", "Ending", "kommen", "arbeiten"],
            "rows": [
                ["ich", "-e", "komme", "arbeite"],
                ["du", "-st", "kommst", "arbeitest"],
                ["er / sie / es", "-t", "kommt", "arbeitet"],
                ["wir", "-en", "kommen", "arbeiten"],
                ["ihr", "-t", "kommt", "arbeitet"],
                ["sie / Sie", "-en", "kommen", "arbeiten"],
            ],
        },
    ],
    "sein-haben-sonderverben": [
        {
            "title": "sein, haben and möchten",
            "headers": ["Person", "sein (to be)", "haben (to have)", "möchten (would like)"],
            "rows": [
                ["ich", "bin", "habe", "möchte"],
                ["du", "bist", "hast", "möchtest"],
                ["er / sie / es", "ist", "hat", "möchte"],
                ["wir", "sind", "haben", "möchten"],
                ["ihr", "seid", "habt", "möchtet"],
                ["sie / Sie", "sind", "haben", "möchten"],
            ],
        },
    ],
    "modalverb-form-position": [
        {
            "title": "Modal verbs in the present",
            "headers": ["Person", "können", "müssen", "dürfen", "wollen", "sollen", "möchten"],
            "rows": [
                ["ich", "kann", "muss", "darf", "will", "soll", "möchte"],
                ["du", "kannst", "musst", "darfst", "willst", "sollst", "möchtest"],
                ["er / sie / es", "kann", "muss", "darf", "will", "soll", "möchte"],
                ["wir", "können", "müssen", "dürfen", "wollen", "sollen", "möchten"],
                ["ihr", "könnt", "müsst", "dürft", "wollt", "sollt", "möchtet"],
                ["sie / Sie", "können", "müssen", "dürfen", "wollen", "sollen", "möchten"],
            ],
        },
    ],
    "plural": [
        {
            "title": "Common plural endings",
            "headers": ["Ending", "Examples", "Typical nouns"],
            "rows": [
                ["-en", "die Frau → die Frauen, die Übung → die Übungen", "most feminine nouns, words in -ung/-heit/-keit/-ion"],
                ["-innen", "die Kundin → die Kundinnen", "feminine forms in -in"],
                ["-er", "das Kind → die Kinder, das Buch → die Bücher", "many short neuter nouns, some masculine nouns"],
                ["-e", "der Stuhl → die Stühle, das Brot → die Brote", "many short nouns"],
                ["no ending", "der Garten → die Gärten, das Brötchen → die Brötchen", "words in -chen/-lein, many words in -er/-el"],
                ["-s", "das Auto → die Autos, das Baby → die Babys", "words from other languages, abbreviations"],
            ],
        },
    ],
    "artikel-system": [
        {
            "title": "Definite and indefinite articles (nominative)",
            "headers": ["", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Definite (the)", "der Mann", "das Kind", "die Frau", "die Leute"],
                ["Indefinite (a)", "ein Mann", "ein Kind", "eine Frau", "— (no article)"],
            ],
        },
    ],
    "akkusativ": [
        {
            "title": "Nominative vs accusative articles",
            "headers": ["", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Nominative", "der / ein Mann", "das / ein Kind", "die / eine Frau", "die / – Leute"],
                ["Accusative", "den / einen Mann", "das / ein Kind", "die / eine Frau", "die / – Leute"],
            ],
        },
    ],
    "dativ": [
        {
            "title": "Nominative vs dative articles",
            "headers": ["", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Nominative", "der / ein Mann", "das / ein Kind", "die / eine Frau", "die / – Leute"],
                ["Dative", "dem / einem Mann", "dem / einem Kind", "der / einer Frau", "den / – Leuten"],
            ],
        },
    ],
    "adj-deklination-nom-akk": [
        {
            "title": "Adjective endings with der/ein/kein (nominative and accusative)",
            "headers": ["", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Nom. – definite", "der nette Mann", "das nette Kind", "die nette Frau", "die netten Leute"],
                ["Nom. – indefinite", "ein netter Mann", "ein nettes Kind", "eine nette Frau", "nette Leute"],
                ["Acc. – definite", "den netten Mann", "das nette Kind", "die nette Frau", "die netten Leute"],
                ["Acc. – indefinite", "einen netten Mann", "ein nettes Kind", "eine nette Frau", "nette Leute"],
            ],
        },
    ],
    "adj-deklination-dativ": [
        {
            "title": "Adjective endings in the dative",
            "headers": ["Article", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["definite", "dem netten Mann", "dem netten Kind", "der netten Frau", "den netten Leuten"],
                ["indefinite", "einem netten Mann", "einem netten Kind", "einer netten Frau", "netten Leuten"],
            ],
        },
    ],
    "adj-deklination-ohne-artikel": [
        {
            "title": "Adjectives without an article",
            "headers": ["", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Nominative", "netter Mann", "nettes Kind", "nette Frau", "nette Leute"],
                ["Accusative", "netten Mann", "nettes Kind", "nette Frau", "nette Leute"],
                ["Dative", "nettem Mann", "nettem Kind", "netter Frau", "netten Leuten"],
            ],
        },
    ],
    "praeteritum-sein-haben": [
        {
            "title": "Simple past of sein and haben",
            "headers": ["Person", "sein (was)", "haben (had)"],
            "rows": [
                ["ich", "war", "hatte"],
                ["du", "warst", "hattest"],
                ["er / sie / es", "war", "hatte"],
                ["wir", "waren", "hatten"],
                ["ihr", "wart", "hattet"],
                ["sie / Sie", "waren", "hatten"],
            ],
        },
    ],
    "konjunktiv2-formen": [
        {
            "title": "Short Konjunktiv II forms",
            "headers": ["Verb", "ich", "du", "er / sie / es", "wir / sie / Sie"],
            "rows": [
                ["sein", "wäre", "wärst", "wäre", "wären"],
                ["haben", "hätte", "hättest", "hätte", "hätten"],
                ["werden", "würde", "würdest", "würde", "würden"],
                ["können", "könnte", "könntest", "könnte", "könnten"],
                ["müssen", "müsste", "müsstest", "müsste", "müssten"],
                ["dürfen", "dürfte", "dürftest", "dürfte", "dürften"],
                ["sollen", "sollte", "solltest", "sollte", "sollten"],
            ],
        },
    ],
    "relativpronomen-nom-akk-dat": [
        {
            "title": "Relative pronouns",
            "headers": ["Case", "masculine", "neuter", "feminine", "plural"],
            "rows": [
                ["Nominative", "der", "das", "die", "die"],
                ["Accusative", "den", "das", "die", "die"],
                ["Dative", "dem", "dem", "der", "denen"],
                ["Genitive", "dessen", "dessen", "deren", "deren"],
            ],
        },
    ],
    "doppelkonnektoren": [
        {
            "title": "Paired connectors",
            "headers": ["Connector", "Meaning", "Example"],
            "rows": [
                ["weder … noch", "neither … nor", "Ich trinke weder Tee noch Kaffee."],
                ["sowohl … als auch", "both … and", "Sowohl Anna als auch Peter kommen."],
                ["entweder … oder", "either … or", "Ich trinke entweder Tee oder Kaffee."],
                ["nicht nur … sondern auch", "not only … but also", "Er spricht nicht nur Deutsch, sondern auch Spanisch."],
            ],
        },
    ],
    "praep-mit-dativ": [
        {
            "title": "Prepositions that always take the dative",
            "headers": ["Preposition", "Typical meaning", "Example"],
            "rows": [
                ["aus", "out of / made of", "Er kommt aus dem Haus."],
                ["bei", "at someone’s place / near", "Ich bin bei Lisa."],
                ["mit", "with / by (transport)", "Ich fahre mit dem Bus."],
                ["nach", "to (cities/countries) / after", "Ich fahre nach Berlin."],
                ["seit", "since / for (still true)", "Ich wohne seit einem Jahr hier."],
                ["von", "from / of", "Ich komme vom Arzt."],
                ["zu", "to (people/places) / at", "Ich gehe zum Arzt."],
            ],
        },
    ],
    "praep-mit-akkusativ": [
        {
            "title": "Prepositions that always take the accusative",
            "headers": ["Preposition", "Meaning", "Example"],
            "rows": [
                ["für", "for", "Ich habe ein Geschenk für dich."],
                ["um", "around", "Wir gehen um den See."],
                ["durch", "through", "Wir gehen durch den Park."],
                ["ohne", "without", "Ich trinke Kaffee ohne Zucker."],
                ["gegen", "against", "Die Mannschaft spielt gegen uns."],
            ],
        },
    ],
    "temporale-praep1": [
        {
            "title": "Time prepositions at a glance",
            "headers": ["Time expression", "Preposition", "Example"],
            "rows": [
                ["years", "no preposition", "2025"],
                ["months and seasons", "im", "im Januar, im Sommer"],
                ["days and dates", "am", "am Montag, am 12.5."],
                ["parts of the day", "am (in der Nacht)", "am Morgen, am Abend"],
                ["clock time", "um", "um 9 Uhr"],
                ["start", "ab / von … an", "ab morgen"],
                ["end", "bis", "bis Freitag"],
                ["past (ago)", "vor", "vor einer Woche"],
                ["future (in)", "in", "in einer Woche"],
                ["since / for (still true)", "seit", "seit einem Monat"],
            ],
        },
    ],
    "wechselpraep-wo": [
        {
            "title": "Two-way prepositions: where? vs where to?",
            "headers": ["Preposition", "Typical meaning", "wo? (+ dative)", "wohin? (+ accusative)"],
            "rows": [
                ["in", "in / into", "im Zimmer", "ins Zimmer"],
                ["an", "at / on (contact)", "am Fenster", "ans Fenster"],
                ["auf", "on top of", "auf dem Tisch", "auf den Tisch"],
                ["vor", "in front of", "vor dem Haus", "vor das Haus"],
                ["hinter", "behind", "hinter dem Baum", "hinter den Baum"],
                ["über", "above / over", "über dem Tisch", "über den Tisch"],
                ["unter", "under", "unter dem Bett", "unter das Bett"],
                ["neben", "next to", "neben dem Stuhl", "neben den Stuhl"],
                ["zwischen", "between", "zwischen den Bäumen", "zwischen die Bäume"],
            ],
        },
    ],
}
