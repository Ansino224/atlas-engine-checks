// Builds a text out of numbers and reads it back, by bytes.
string seen = "é"; // lang-ignore
void tick(Place& p) {
    seen += formatInt(p.count) + ";";
    p.count = int(seen.length()) * 100 + seen.findFirst(";") * 10;
    if (seen.substr(2, 1) == "0" && seen > "z") {
        p.count += 1;
    }
}
