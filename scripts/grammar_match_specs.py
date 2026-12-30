"""Sentence-matching specs for the grammar catalog (catalog schema v2).

Every spec maps to one catalog topic slug:

    "slug": {
        "confidence": 0.0-1.0,   # how sure the detector is when a rule fires
        "rules": [ { "type": ... }, ... ],
    }

Words are lowercase and "folded" (ß -> ss), matching what the Rust detector
does to sentence tokens before comparing.

Rule types (interpreted by src/grammar.rs):
  {"type": "word", "words": [...]}
      any single token equals one of the words
  {"type": "sequence", "parts": [[...], [...]], "window": N}
      each part (list of alternatives) occurs in order; the whole match
      spans at most N tokens
  {"type": "aux", "aux": [...], "tail": "participle"|"infinitive", "window": N}
      an auxiliary form followed by a participle- or infinitive-like token
  {"type": "aux_participle_word", "aux": [...], "words": [...], "window": N}
      an auxiliary form, then a participle-like token, then one of words
  {"type": "participle"}
      any participle-like token (weaker, for the participle topic itself)
  {"type": "double_infinitive", "aux": [...]}
      haben form followed by two infinitive-like tokens (Ersatzinfinitiv)
  {"type": "suffix", "suffixes": [...], "min_len": N, "exclude": [...]}
  {"type": "prefix", "prefixes": [...]}
  {"type": "start_word", "words": [...]}
  {"type": "yes_no_question"}
  {"type": "zu_infinitive"}
"""


def _word(*words):
    return {"type": "word", "words": list(words)}


def _spec(confidence, *rules):
    return {"confidence": confidence, "rules": list(rules)}


MODAL_PRESENT = [
    "kann", "kannst", "können", "könnt", "muss", "musst", "müssen", "müsst",
    "darf", "darfst", "dürfen", "dürft", "will", "willst", "wollen", "wollt",
    "soll", "sollst", "sollen", "sollt", "möchte", "möchtest", "möchten", "möchtet",
]

SPECS = {
    # ---------------------------------------------------------------- A1 --
    "modalverb-form-position": _spec(
        0.9, {"type": "aux", "aux": MODAL_PRESENT, "tail": "infinitive", "window": 12}),
    "modalverb-bedeutung-1": _spec(
        0.65, _word("kann", "kannst", "können", "könnt", "will", "willst", "wollen",
                    "wollt", "möchte", "möchtest", "möchten", "möchtet")),
    "modalverb-bedeutung-2": _spec(
        0.65, _word("muss", "musst", "müssen", "müsst", "darf", "darfst", "dürfen",
                    "dürft", "soll", "sollst", "sollen", "sollt")),
    "w-fragen": _spec(
        0.85, {"type": "start_word",
               "words": ["wer", "wie", "was", "wo", "wohin", "woher", "wann", "warum",
                         "weshalb", "wieso", "welcher", "welche", "welches", "welchem",
                         "welchen", "wem", "wen", "wessen"]}),
    "ja-nein-fragen": _spec(0.8, {"type": "yes_no_question"}),
    "negation": _spec(
        0.9, _word("nicht", "kein", "keine", "keinen", "keinem", "keiner", "keines", "keins")),
    "akkusativ": _spec(
        0.6, _word("einen", "keinen", "meinen", "deinen", "seinen", "ihren", "unseren", "euren")),
    "possessivartikel": _spec(
        0.72, _word("mein", "meine", "meinen", "meinem", "meiner", "meines",
                    "dein", "deine", "deinen", "deinem", "deiner", "deines",
                    "seine", "seinen", "seinem", "seiner", "seines",
                    "unser", "unsere", "unseren", "unserem", "unserer",
                    "euer", "eure", "euren", "eurem", "eurer")),
    "welcher-dieser": _spec(
        0.88, _word("welcher", "welche", "welches", "welchem", "welchen",
                    "dieser", "diese", "dieses", "diesem", "diesen")),
    "personalpronomen-akk-dat": _spec(
        0.72, _word("mich", "mir", "dich", "dir", "ihn", "ihm", "ihnen", "uns", "euch")),
    "verben-mit-dativ": _spec(
        0.82, _word("helfe", "hilfst", "hilft", "helfen", "helft", "geholfen", "hilf",
                    "danke", "dankst", "dankt", "danken", "dankte", "gedankt",
                    "antworte", "antwortest", "antwortet", "antworten", "geantwortet",
                    "gratuliere", "gratulierst", "gratuliert", "gratulieren",
                    "gefällt", "gefallen", "gehöre", "gehörst", "gehört", "gehören",
                    "gehörte", "gehörten", "passen", "passt", "passe", "schmeckt",
                    "schmecken", "schmeckte", "zuhören", "zuhört")),
    "fragen-wer-wen-wem-was": _spec(
        0.88, _word("wem"),
        {"type": "start_word", "words": ["wer", "wen", "wem", "was"]}),
    "praeteritum-sein-haben": _spec(
        0.82, _word("war", "warst", "waren", "wart", "hatte", "hattest", "hatten", "hattet")),
    "perfekt-haben": _spec(
        0.9, {"type": "aux", "aux": ["habe", "hast", "hat", "haben", "habt"],
              "tail": "participle", "window": 12}),
    "perfekt-sein": _spec(
        0.84, {"type": "aux", "aux": ["bin", "bist", "ist", "sind", "seid"],
               "tail": "participle", "window": 12}),
    "partizip2-bildung": _spec(0.62, {"type": "participle"}),
    "praeteritum-modalverben": _spec(
        0.9, _word("konnte", "konntest", "konnten", "konntet",
                   "musste", "musstest", "mussten", "musstet",
                   "durfte", "durftest", "durften", "durftet",
                   "wollte", "wolltest", "wollten", "wolltet",
                   "sollte", "solltest", "sollten", "solltet")),
    "reflexive-verben": _spec(0.8, _word("sich")),

    # ---------------------------------------------------------------- A2 --
    "praep-mit-dativ": _spec(0.6, _word("aus", "bei", "mit", "nach", "seit", "von", "zu")),
    "praep-mit-akkusativ": _spec(0.8, _word("für", "um", "durch", "ohne", "gegen")),
    "komparativ-vergleichssaetze": _spec(0.62, _word("als")),
    "superlativ": _spec(
        0.7, {"type": "suffix", "suffixes": ["sten", "ste", "ster", "stes", "stem"],
              "min_len": 6, "exclude": ["fenster", "meister", "beste", "besten", "bester",
                                      "bestes", "bestem", "nächstes", "nächste", "nächsten",
                                      "nächster", "nächstem", "wusste", "musste", "müsste",
                                      "könnte", "wüsste"]}),
    "hauptsaetze-position0": _spec(0.62, _word("aber", "denn", "oder")),
    "hauptsaetze-position1": _spec(
        0.82, _word("deshalb", "deswegen", "darum", "sonst", "dann", "danach", "anschliessend")),
    "nebensaetze-weil-wenn-dass": _spec(0.9, _word("weil", "wenn", "dass")),
    "partikeln": _spec(0.6, _word("denn", "doch", "mal")),
    "wortbildung": _spec(
        0.65, {"type": "suffix", "suffixes": ["chen", "lein", "ung", "ungen", "heit",
                                               "heiten", "keit", "keiten", "erin", "innen",
                                               "schaft", "schaften"], "min_len": 5}),
    "negationswoerter-erweitert": _spec(
        0.88, _word("nie", "niemals", "niemand", "niemanden", "niemandem", "nichts", "ohne")),
    "lokale-adverbien": _spec(
        0.72, _word("oben", "unten", "links", "rechts", "vorne", "vorn", "hinten",
                    "dorthin", "dahin", "dort")),

    # ---------------------------------------------------------------- B1 --
    "praeteritum-system": _spec(
        0.7, _word("ging", "gingst", "gingen", "gingt", "kam", "kamst", "kamen", "kamt",
                   "sah", "sahen", "sahst", "gab", "gaben", "gabst", "stand", "standen",
                   "lag", "lagen", "fuhr", "fuhren", "lief", "liefen", "blieb", "blieben",
                   "fand", "fanden", "sprach", "sprachen", "nahm", "nahmen", "hieß",
                   "hiessen", "wusste", "wussten", "sagte", "sagten", "machte", "machten",
                   "arbeitete", "arbeiteten", "wohnte", "wohnten")),
    "plusquamperfekt": _spec(
        0.9, {"type": "aux", "aux": ["hatte", "hattest", "hatten", "hattet",
                                     "war", "warst", "waren", "wart"],
              "tail": "participle", "window": 12}),
    "praepositionaladverbien": _spec(
        0.82, _word("dafür", "daran", "darauf", "davon", "darüber", "damit", "dabei",
                    "dagegen", "danach", "daneben", "daraus", "darunter", "womit", "woran",
                    "worauf", "worüber", "wofür", "woher", "wohin", "worin", "wovon")),
    "konjunktiv2-formen": _spec(
        0.88, _word("wäre", "wären", "wärst", "hätte", "hätten", "hättest",
                    "würde", "würden", "würdest", "könnte", "könnten", "könntest",
                    "müsste", "müssten", "müsstest", "dürfte", "dürften", "dürftest",
                    "sollte", "sollten", "solltest", "wollte", "wollten", "wolltest",
                    "ginge", "gäbe", "fände", "bräuchte", "wüsste", "ließe", "liesse",
                    "käme", "kämen", "bliebe", "sähe")),
    "passiv-grundlagen": _spec(
        0.88, {"type": "aux", "aux": ["werde", "wirst", "wird", "werden", "werdet"],
               "tail": "participle", "window": 10}),
    "passiv-vergangenheit": _spec(
        0.9, {"type": "aux", "aux": ["wurde", "wurdest", "wurden", "wurdet"],
              "tail": "participle", "window": 10},
        _word("worden")),
    "futur1": _spec(
        0.72, {"type": "aux", "aux": ["werde", "wirst", "wird", "werden", "werdet"],
               "tail": "infinitive", "window": 12}),
    "werden-funktionen": _spec(
        0.7, _word("werde", "wirst", "wird", "werden", "werdet", "geworden", "worden")),
    "lassen": _spec(0.84, _word("lasse", "lässt", "lasst", "lassen", "ließ", "liessen",
                                "gelassen")),
    "positions-direktionsverben": _spec(
        0.74, _word("stehen", "steht", "stand", "standen", "gestanden",
                    "sitzen", "sitzt", "saß", "saßen", "gesessen",
                    "liegen", "liegt", "lag", "lagen", "gelegen",
                    "hängen", "hängt", "hing", "gehangen",
                    "stellen", "stellt", "stellte", "stellten", "gestellt",
                    "setzen", "setzt", "setzte", "setzten", "gesetzt",
                    "legen", "legt", "legte", "legten", "gelegt")),
    "genitiv": _spec(
        0.68, _word("des", "dessen", "deren", "eines", "meinetwegen", "deinetwegen",
                    "seinetwegen", "unseretwegen")),
    "n-deklination": _spec(
        0.82, _word("herrn", "kollegen", "jungen", "studenten", "menschen", "nachbarn",
                    "helden", "prinzen", "herren", "grafen", "bauern", "bären", "löwen",
                    "namen", "gedanken", "glaubens", "friedens")),
    "adj-als-nomen-personen": _spec(
        0.8, _word("jugendliche", "jugendlicher", "jugendlichen", "jugendlichem",
                   "erwachsene", "erwachsener", "erwachsenen", "erwachsenem",
                   "angestellte", "angestellter", "angestellten", "angestelltem",
                   "arbeitslose", "arbeitsloser", "arbeitslosen",
                   "verliebte", "verliebter", "verliebten",
                   "verletzte", "verletzter", "verletzten",
                   "obdachlose", "obdachloser", "obdachlosen")),
    "indirekte-fragen": _spec(0.82, _word("ob")),
    "infinitiv-mit-zu": _spec(0.82, {"type": "zu_infinitive"}),
    "relativsaetze-2": _spec(0.85, _word("denen")),
    "wenn-als": _spec(0.8, _word("wenn", "als")),
    "temporale-nebensaetze": _spec(0.85, _word("bevor", "nachdem", "während", "seitdem")),
    "finalsaetze": _spec(
        0.85, {"type": "sequence", "parts": [["um"], ["zu"]], "window": 14},
        _word("damit")),
    "doppelkonnektoren": _spec(
        0.88, {"type": "sequence", "parts": [["weder"], ["noch"]], "window": 16},
        {"type": "sequence", "parts": [["sowohl"], ["als"]], "window": 16},
        {"type": "sequence", "parts": [["entweder"], ["oder"]], "window": 16},
        {"type": "sequence", "parts": [["nicht"], ["sondern"]], "window": 16},
        _word("sondern")),
    "vergleichssaetze-je-desto": _spec(
        0.92, {"type": "sequence", "parts": [["je"], ["desto"]], "window": 14},
        {"type": "sequence", "parts": [["je"], ["umso"]], "window": 14}),
    "praep-mit-genitiv": _spec(
        0.8, _word("während", "wegen", "trotz", "innerhalb", "ausserhalb", "aufgrund", "statt")),
    "partizip1-als-adjektiv": _spec(
        0.7, {"type": "suffix", "suffixes": ["end", "ende", "ender", "enden", "endem", "endes"],
              "min_len": 6, "exclude": ["abend", "abends", "jugend", "gegend"]}),

    # ----------------------------------------------------------- B2 / C1 --
    "auch-fokuspartikeln": _spec(
        0.62, _word("auch", "sogar", "lediglich", "bloß", "ausgerechnet", "nur", "selbst")),
    "konjunktiv2-formen-vertiefung": _spec(
        0.85, _word("ginge", "gäbe", "fände", "bräuchte", "wüsste", "ließe", "liesse",
                    "käme", "kämen", "bliebe", "sähe")),
    "konjunktiv2-vergangenheit": _spec(
        0.9, {"type": "aux", "aux": ["hätte", "hätten", "hättest", "wäre", "wären", "wärst"],
              "tail": "participle", "window": 12}),
    "hoeflichkeit-vorschlaege-vorwuerfe": _spec(
        0.72, _word("würden", "würde", "könnten", "könntest", "dürfte", "dürften",
                    "solltest", "sollten", "könnte")),
    "irreale-vergleiche-folgen": _spec(
        0.85, {"type": "sequence", "parts": [["als"], ["ob"]], "window": 2},
        {"type": "sequence", "parts": [["als"], ["wenn"]], "window": 2}),
    "passiv-alle-zeiten": _spec(
        0.8, {"type": "aux", "aux": ["werde", "wirst", "wird", "werden", "werdet",
                                     "wurde", "wurdest", "wurden", "wurdet"],
              "tail": "participle", "window": 10}),
    "passiv-modalverben": _spec(
        0.9, {"type": "aux_participle_word",
              "aux": MODAL_PRESENT + ["müsste", "müssten", "könnte", "könnten",
                                      "dürfte", "dürften", "sollte", "sollten"],
              "words": ["werden"], "window": 16}),
    "passiversatz-sich-lassen": _spec(
        0.88, {"type": "sequence",
               "parts": [["lässt", "lassen", "ließ", "liessen", "ließe", "liesse"], ["sich"]],
               "window": 3},
        {"type": "sequence",
         "parts": [["sich"], ["lassen", "lässt", "ließ", "liessen", "ließe", "liesse"]],
         "window": 4}),
    "passivbedeutung-formen": _spec(0.62, _word("gehören", "gehört", "gehörte", "gehörten")),
    "lokale-praep-weitere": _spec(
        0.82, _word("innerhalb", "ausserhalb", "oberhalb", "unterhalb", "entlang", "inmitten",
                    "unweit", "jenseits", "diesseits", "beidseits", "gegenüber")),
    "kausale-praep": _spec(
        0.88, _word("aufgrund", "infolge", "angesichts", "dank", "anlässlich", "kraft", "mangels")),
    "referenz-praep": _spec(
        0.88, _word("laut", "zufolge", "gemäss", "hinsichtlich", "bezüglich", "entsprechend")),
    "praep-positionen": _spec(
        0.8, _word("zuliebe", "zufolge", "halber", "gegenüber", "entlang", "ungeachtet", "gemäss")),
    "sprechende-praep": _spec(
        0.88, _word("zuliebe", "mittels", "mithilfe", "anhand", "zwecks", "entgegen",
                    "ungeachtet", "seitens", "vonseiten", "anstelle")),
    "verben-mit-genitiv": _spec(
        0.85, _word("bedürfen", "bedarf", "gedenken", "gedachte", "bezichtigt", "bezichtigen",
                    "verdächtigt", "verdächtigen", "beschuldigt", "beschuldigen", "rühmt",
                    "rühmen")),
    "verben-nomen-adj-mit-praep": _spec(
        0.76, _word("darauf", "daran", "darüber", "davon", "dafür", "womit", "woran", "worauf",
                    "worüber", "wofür", "worin")),
    "besondere-perfektformen": _spec(
        0.88, {"type": "double_infinitive", "aux": ["habe", "hast", "hat", "haben", "habt"]}),
    "futur-vermutung-zukunft": _spec(
        0.9, {"type": "aux_participle_word",
              "aux": ["werde", "wirst", "wird", "werden", "werdet"],
              "words": ["haben", "sein"], "window": 16},
        {"type": "aux", "aux": ["werde", "wirst", "wird", "werden", "werdet"],
         "tail": "infinitive", "window": 12}),
    "modalverben-vertiefung": _spec(0.65, _word("brauche", "brauchst", "braucht", "brauchen")),
    "modalvermutung-gegenwart": _spec(
        0.72, _word("dürfte", "dürften", "müsste", "müssten", "könnte", "könnten")),
    "modalvermutung-vergangenheit": _spec(
        0.92, {"type": "aux_participle_word",
               "aux": ["muss", "müsste", "müssen", "dürfte", "dürften", "kann", "könnte",
                       "könnten"],
               "words": ["sein", "haben", "gewesen"], "window": 16}),
    "genitiv-vertiefung": _spec(
        0.88, _word("dessen", "deren", "meinetwegen", "deinetwegen", "seinetwegen",
                    "unseretwegen", "euretwegen", "derentwegen")),
    "drei-deklinationen": _spec(
        0.8, _word("angestellte", "angestellter", "angestellten",
                   "erwachsene", "erwachsener", "erwachsenen",
                   "verwandte", "verwandter", "verwandten",
                   "bekannte", "bekannter", "bekannten",
                   "arbeitslose", "arbeitsloser", "arbeitslosen",
                   "berufstätige", "berufstätiger", "berufstätigen",
                   "kranke", "kranker", "kranken",
                   "verlobte", "verlobter", "verlobten",
                   "verrückte", "verrückter", "verrückten",
                   "selbstständige", "selbstständiger", "selbstständigen")),
    "indefinitpronomen-deklination": _spec(
        0.68, _word("irgendein", "irgendeine", "irgendeinen", "irgendeinem", "irgendeiner",
                    "irgendwelche", "irgendwelchen", "irgendwelcher", "welche", "welchem",
                    "welchen", "welcher")),
    "indefinitpronomen-menschen": _spec(
        0.78, _word("jemand", "jemanden", "jemandem", "niemand", "niemanden", "niemandem",
                    "jeder", "jede", "jedes", "jedem", "jeden", "alle")),
    "indefinitpronomen-dinge": _spec(0.7, _word("nichts", "alles", "etwas", "beides")),
    "indirekte-rede-konjuktiv1": _spec(0.85, _word("sei", "seien", "seist")),
    "indirekte-rede-aufforderungen": _spec(
        0.8, {"type": "aux_participle_word", "aux": ["soll", "sollen", "will", "wollen"],
              "words": ["haben", "sein"], "window": 14}),
    "temporale-nebensaetze-vertiefung": _spec(
        0.88, _word("sobald", "solange", "sooft", "ehe")),
    "kausale-konzessive-nebensaetze": _spec(0.88, _word("obwohl", "wobei")),
    "konsekutive-nebensaetze": _spec(
        0.9, _word("sodass", "weshalb", "weswegen", "dermassen")),
    "konditionale-adversative-nebensaetze": _spec(
        0.9, _word("falls", "sofern", "wohingegen")),
    "modale-nebensaetze": _spec(0.9, _word("indem", "dadurch", "wodurch")),
    "finale-modale-infinitive": _spec(
        0.86, {"type": "sequence", "parts": [["ohne"], ["zu"]], "window": 14},
        {"type": "sequence", "parts": [["anstatt", "statt"], ["zu"]], "window": 14},
        {"type": "sequence", "parts": [["um"], ["zu"]], "window": 14},
        _word("damit")),
    "relativpronomen-nom-akk-dat": _spec(0.84, _word("denen")),
    "relativpronomen-genitiv": _spec(0.88, _word("deren", "dessen")),
    "relativpronomen-w-als": _spec(
        0.8, _word("worüber", "woran", "worauf", "womit", "wofür", "wovon", "worin", "wodurch")),
    "doppelkonnektoren-vertiefung": _spec(
        0.88, {"type": "sequence", "parts": [["teils"], ["teils"]], "window": 14},
        {"type": "sequence", "parts": [["einerseits"], ["andererseits"]], "window": 16},
        {"type": "sequence", "parts": [["bald"], ["bald"]], "window": 14}),
    "negationswoerter-vertiefung": _spec(
        0.8, _word("nie", "niemals", "nirgends", "niegendwo", "niemand", "niemanden", "nichts")),
    "irgend": _spec(0.92, {"type": "prefix", "prefixes": ["irgend"]}),
    "position-direktion": _spec(
        0.85, _word("rauf", "runter", "rüber", "rein", "raus", "draussen", "drinnen", "drüben",
                    "hinauf", "herab", "herauf", "hinunter", "herunter")),
    "funktionsverbgefuege-1": _spec(
        0.6, _word("entscheidung", "antrag", "abschied", "kenntnis", "verfügung", "rolle", "kauf")),
    "funktionsverbgefuege-2": _spec(
        0.76, _word("versetzen", "versetzt", "geraten", "gerät", "geriet", "unterziehen",
                    "bedürfen", "bedarf")),
    "da-woerter": _spec(
        0.74, _word("dabei", "davon", "dafür", "darauf", "dagegen", "damit", "dazu", "daher",
                    "daran", "darüber", "danach", "daneben", "daraus")),
    "modalpartikeln": _spec(0.66, _word("doch", "mal", "halt", "wohl", "ruhig", "etwa")),
    "nominalisierung": _spec(
        0.58, {"type": "suffix", "suffixes": ["ung", "ungen", "heit", "keiten", "keit", "ion",
                                               "ität", "schafft", "schaft", "massnahme"],
               "min_len": 6}),
    "partizipialgruppen": _spec(
        0.78, _word("betrachtet", "geschätzt", "gesagt", "formuliert", "genommen", "angenommen",
                    "abgesehen", "verglichen", "ausgehend")),
    "weiterfuehrende-nebensaetze": _spec(
        0.78, _word("worüber", "woran", "wofür", "womit", "wodurch", "weshalb", "weswegen")),
    "passiversatzformen": _spec(
        0.85, {"type": "sequence",
               "parts": [["lässt", "lassen", "ließ", "liessen", "ließe", "liesse"], ["sich"]],
               "window": 3},
        _word("lösbar", "erklärbar", "verständlich")),
}
