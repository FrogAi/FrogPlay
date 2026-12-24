# Who has the screen and the main sound: only the phone says so, in modesChanged and in its answers to changeModes

SCREEN = 1
SOUND = 2

# transferType, as catplay reads it. What was taken or borrowed is given back by the next number
BORROW = 3
TAKE = 1

# entity, as catplay and xcertplay read it, and as the original software counts (3:1100, 3:1443)
CAR = 2
PHONE = 1

SPEECH = 1  # An appStateID, beside 2 for a call and 3 for directions

NAMES = {
    SCREEN: "the screen",
    SOUND: "the main sound",
}

# What has to be the phone's before it opens a stream of a type (2:1147, 2:2430)
NEEDS = {
    100: SOUND,
    110: SCREEN,
}


class Modes:
    def __init__(self, info, report):
        resources = info["modes"]["resources"]

        # Until the car has asked for the screen and has its answer, the phone may not say that it has it: catplay's
        # issue 76. Later it may take it back at any time, since the car's claim lets it. A real iPhone did after 0.3 s
        self.keeps_screen = True
        self.speaks = False

        # How the car claims something at the start, and later too. That it stays the same is a guess, from /info
        self.claims = {resource["transferType"]: resource for resource in resources}
        self.held = {resource["resourceID"]: resource["transferType"] for resource in resources}
        self.owners = {resource["resourceID"]: CAR for resource in resources}

        self.report = report

    def give(self, resource):
        if resource == SCREEN:
            self.keeps_screen = False

        return {
            "resourceID": resource,
            "transferType": self.held.pop(resource) + 1,
        }

    # The whole state comes each time, and all three fields of each resource
    def hear(self, params):
        owners = {resource["resourceID"]: (resource["entity"], resource["permanentEntity"])
                  for resource in params["resources"]}
        states = {state["appStateID"]: state["entity"] for state in params["appStates"]}

        if (sorted(owners), sorted(states)) != ([1, 2], [1, 2, 3]):
            self.report(f"The phone says only part of who has what: {params}")

        self.owners.update({resource: owner for resource, (owner, _) in owners.items()})
        self.speaks = states.get(SPEECH) == PHONE

        if self.keeps_screen and self.owners[SCREEN] == PHONE:
            self.report("The phone says that it has the screen, which the car hasn't given")

    def need(self, stream):
        resource = NEEDS.get(stream["type"])

        if resource and self.owners[resource] != PHONE:
            self.report(f"The phone opened a stream of type {stream['type']} while the car still had {NAMES[resource]}")
        if stream.get("audioType") == "speechRecognition" and not self.speaks:
            self.report("The phone opened Siri's sound without saying that it speaks")

    def settle(self, asked, answer):
        if not answer or answer["status"]:
            self.report(f"The phone answered changeModes with {answer}")
            return
        self.hear(answer["params"])
        self.keeps_screen = False

        for resource in asked:
            number = resource["resourceID"]

            if resource["transferType"] in (BORROW, TAKE) and self.owners[number] != CAR:
                self.report(f"The car took {NAMES[number]}, and the phone still has it")

    def take(self, resource, kind):
        if resource == SCREEN:
            self.keeps_screen = True
        self.held[resource] = kind

        return {
            **self.claims[kind],
            "resourceID": resource,
        }
