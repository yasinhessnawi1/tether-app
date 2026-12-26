"""Made-up entries, the same on every run. Nobody's words, nobody's projects."""

import json
import random
import sys

# (kind of question, days ago, what was said, the question)
# same: shares a whole word that matters. part: only a part of a word, or another ending.
# meaning: other words, same language. cross: asked in the other language.
FACTS = [
    ("same", 14, "We decided to keep the orders in SQLite and not in a server database.", "What did we decide about SQLite?"),
    ("same", 41, "The harbour map loads its tiles from our own cache for thirty days.", "How long does the harbour map keep its tiles?"),
    ("same", 3, "The newsletter goes out on Tuesdays at nine, never on Mondays.", "When does the newsletter go out?"),
    ("same", 77, "Invoices are numbered per year and start again at one in January.", "How are invoices numbered?"),
    ("same", 20, "Vi ble enige om at kvitteringen skal vise mva på egen linje.", "Hva ble vi enige om med kvitteringen?"),
    ("same", 60, "Kartet over bryggene tegnes på nytt bare når noen flytter en båt.", "Når tegnes kartet over bryggene på nytt?"),
    ("same", 9, "Regnskapet eksporteres hver fredag klokka tre.", "Når eksporteres regnskapet?"),
    ("same", 120, "The CI runs only on pull requests, to save minutes.", "When does the CI run?"),
    ("same", 33, "PR titles start with the name of the module.", "How should a PR be titled?"),
    ("part", 25, "Varslingsreglene for medlemmer skal kunne slås av hver for seg.", "Hva sa vi om regler for varsling?"),
    ("part", 50, "Innloggingssiden skal ikke huske e-postadressen på delte maskiner.", "Hva bestemte vi om innlogging på delte maskiner?"),
    ("part", 11, "Betalingsløsningen bytter leverandør etter påske.", "Når bytter vi leverandør for betaling?"),
    ("part", 88, "Medlemskontingenten trekkes i to rater.", "Hvordan trekkes kontingent for et medlem?"),
    ("part", 17, "Deleting an account keeps the receipts for five years.", "What is kept when accounts are deleted?"),
    ("part", 36, "Bookings that overlap are refused by the server, not by the page.", "Who refuses an overlapping booking?"),
    ("part", 64, "Sikkerhetskopiene ligger i to land og slettes etter nitti dager.", "Hvor lenge beholdes en sikkerhetskopi før sletting?"),
    ("part", 5, "The importer skips rows without a date and lists them at the end.", "What does importing do with a row that has no date?"),
    ("part", 29, "Søkefeltet i båtregisteret skal finne delvise navn.", "Hva skal søket i registeret finne?"),
    ("meaning", 14, "We dropped the dark theme because nobody on the team would maintain it.", "Why is there no night mode?"),
    ("meaning", 45, "Customers may send things back within sixty days.", "What is our return policy?"),
    ("meaning", 8, "The button at checkout stays green, the red one frightened people.", "Which colour did we pick for paying?"),
    ("meaning", 100, "Large pictures are shrunk on the phone before they are sent.", "Where do we compress photos?"),
    ("meaning", 21, "Vi sluttet å sende tekstmeldinger fordi det ble for dyrt.", "Hvorfor droppet vi SMS?"),
    ("meaning", 38, "Gamle båter beholder plassen sin til eieren sier den opp.", "Når mister et fartøy liggeplassen?"),
    ("meaning", 70, "Ansatte ser bare vaktene i sin egen avdeling.", "Hvem har tilgang til turnusen?"),
    ("meaning", 12, "Feil i nattjobben skal vekke den som har vakt, ikke hele laget.", "Hvem varsles når den automatiske kjøringen svikter?"),
    ("meaning", 55, "Prices are shown with tax to private people and without it to companies.", "Do businesses see VAT?"),
    ("cross", 14, "Vi valgte å legge serveren i Finland på grunn av prisen.", "Why did we choose where the server is hosted?"),
    ("cross", 31, "Passordet må ha minst tolv tegn, og det skal ikke byttes jevnlig.", "What are the rules for passwords?"),
    ("cross", 66, "Årsmøtet får en egen side med påmelding.", "What did we plan for the annual meeting?"),
    ("cross", 7, "Rabatten for studenter gjelder bare om høsten.", "When does the student discount apply?"),
    ("cross", 90, "Loggene slettes etter to uker.", "How long are logs kept?"),
    ("cross", 19, "The map must work without a network connection.", "Må kartet virke uten nett?"),
    ("cross", 48, "Guests can book a berth without making an account.", "Kan gjester reservere plass uten konto?"),
    ("cross", 80, "We translate the emails by hand and never by machine.", "Hvordan oversetter vi e-postene?"),
    ("cross", 26, "The old website is switched off in March.", "Når slår vi av den gamle nettsiden?"),
]

EN = (
    ["We looked at", "The session finished", "I asked about", "Next week we test", "Somebody changed", "The owner wants to see", "There was a question about", "We talked about", "It is not clear who owns", "Two tests failed in", "The page shows", "Please remember to check"],
    ["the server", "the booking page", "the invoices", "the member list", "the login", "the map", "the search field", "the receipts", "the nightly job", "the emails", "the import", "the price list", "the start page", "the calendar", "the photo upload", "the account settings", "the database", "the harbour office", "the discount", "the logs"],
    ["because it was slow on old phones", "and left the rest for tomorrow", "after the last release", "with the new colours", "before the meeting", "and found nothing wrong", "since a row had no date", "for the third time this month", "while the network was down", "and wrote it in the notes", "so that people can pay faster", "when two people book at once", "and the answer is still open", "without changing the tests"],
)
NO = (
    ["Vi så på", "Økten ble ferdig med", "Jeg spurte om", "Neste uke tester vi", "Noen endret", "Eieren vil se", "Det kom et spørsmål om", "Vi snakket om", "Det er uklart hvem som eier", "To tester feilet i", "Siden viser", "Husk å sjekke"],
    ["serveren", "bestillingssiden", "fakturaene", "medlemslista", "innloggingen", "kartet", "søkefeltet", "kvitteringene", "nattjobben", "e-postene", "importen", "prislista", "forsiden", "kalenderen", "bildeopplastingen", "kontoinnstillingene", "databasen", "havnekontoret", "rabatten", "loggene"],
    ["fordi den var treg på gamle telefoner", "og lot resten ligge til i morgen", "etter forrige utgivelse", "med de nye fargene", "før møtet", "og fant ingen feil", "siden en rad manglet dato", "for tredje gang denne måneden", "mens nettet var nede", "og skrev det i notatene", "slik at folk betaler raskere", "når to bestiller samtidig", "og svaret er fortsatt åpent", "uten å endre testene"],
)


def entries(count: int) -> list[dict]:
    """`days`: how long ago. The facts stand among the others, by their age."""
    r = random.Random(7)
    out = [{"days": float(d), "text": t, "fact": i} for i, (_, d, t, _) in enumerate(FACTS)]
    while len(out) < count:
        a, b, c = r.choice((EN, NO))
        text = " ".join(f"{r.choice(a)} {r.choice(b)} {r.choice(c)}." for _ in range(r.randint(1, 4)))
        out.append({"days": round(r.uniform(0.05, 180), 3), "text": f"{text} [{r.randint(1, 99999)}]"})
    out.sort(key=lambda e: -e["days"])
    for i, e in enumerate(out):
        e["id"] = f"trial::episodic::e-{i:05d}"
    return out


if __name__ == "__main__":
    for e in entries(int(sys.argv[1])):
        print(json.dumps(e, ensure_ascii=False))
