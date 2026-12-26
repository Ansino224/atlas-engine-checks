// Classes, interfaces and mixins.
interface Shape {
    double area() const;
    string name {
        get const;
    }
}

interface Named : Shape, Other {
    void rename(const string &in name);
}

shared interface Remote;

mixin class Counted {
    int count = 0;

    void touch() {
        count++;
    }
}

abstract class Base : Shape {
    protected double size;
    private int id = 0;
    Obj@ link;

    Base() {}

    Base(double size) {
        this.size = size;
    }

    ~Base() {}

    double area() const {
        return size * size;
    }

    string name {
        get const {
            return "base";
        }
    }

    int value {
        get {
            return id;
        }
        set {
            id = value;
        }
    }

    private void hidden() {}

    funcdef void Listener(Base@ source);
}

final shared class Square : Base, Counted {
    Square(double side) {
        super(side);
    }

    double area() const override final {
        return Base::area();
    }

    bool opEquals(const Square &in other) const property {
        return size == other.size;
    }
}

class Forward;

external shared class Elsewhere;
