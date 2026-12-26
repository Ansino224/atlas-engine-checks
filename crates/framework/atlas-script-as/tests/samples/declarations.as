// Declarations at file and namespace level.
namespace tools::util {
    int counter = 0;
    const double scale = 2.5, offset = -1.0;

    int next() {
        counter += 1;
        return counter;
    }

    namespace inner {
        void reset() {
            counter = 0;
        }
    }
}

enum Colour {
    Red,
    Green = 4,
    Blue
}

shared enum Flags {
    None = 0,
    All = 0xff,
}

external enum Remote;

typedef double real;
funcdef bool Predicate(int value);
shared funcdef void Callback(const string &in name, int &out code);
import int helper(float x) from "other";

external shared void remoteCall();
string greeting = "hello";
Point origin(0, 0);
array<int> primes = {2, 3, 5, 7};
int[] empty;

void main() {}

void noArguments(void) {}

int sum(int first, int second = 2, ...) {
    return first + second;
}
