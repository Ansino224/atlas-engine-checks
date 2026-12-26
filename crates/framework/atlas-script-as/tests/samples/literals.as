// Number, string and comment forms.
/* A block comment
   across lines. */
int dec = 123;
int hex = 0xFF + 0X1f;
int bin = 0b1010 + 0B11;
int oct = 0o17 + 0O7;
int decimal = 0d99 + 0D1;
double r1 = 1.5;
double r2 = .5;
double r3 = 1.;
double r4 = 1e10 + 2.5E-3 + 3e+2;
float f1 = 1.5f + 1e3f + 2.F;
string s1 = "escaped \"quote\" and \\ and \n";
string s2 = 'single \' quote';
string s3 = """heredoc
across "lines"
""";
string joined = "one" "two" 'three';
bool yes = true; // A trailing comment.
bool no = false; /* A trailing block comment. */
// A comment on its own line.

/* Before */ int x = /* inside */ 1;

void commented() {
    // First line of the body.
    int y = 2; // After a statement.
    /* Before a statement. */
    y++;
    // Last line of the body.
}
