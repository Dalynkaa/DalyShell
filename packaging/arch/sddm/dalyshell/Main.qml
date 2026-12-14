import QtQuick 2.15
import QtQuick.Controls 2.15
import SddmComponents 2.0

Rectangle {
    id: root
    width: 1920
    height: 1080
    color: "#0D0E12"

    readonly property color accentColor: config.accentColor || "#A78BFA"
    readonly property color surfaceColor: config.surfaceColor || "#131419"
    readonly property color textColor: config.textColor || "#F0F1F4"
    readonly property color mutedColor: config.mutedColor || "#8E93A0"
    readonly property string uiFont: config.fontFamily || "Inter"

    Image {
        id: bgImage
        anchors.fill: parent
        source: config.background || ""
        fillMode: Image.PreserveAspectCrop
        visible: status === Image.Ready
    }

    Rectangle {
        anchors.fill: parent
        color: "#880B0C10"
    }

    // Center Clock + Clean Borderless Login Stack (1:1 with DalyLock)
    Column {
        anchors.centerIn: parent
        spacing: 28
        width: 300

        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 6

            Text {
                id: clockTime
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatTime(new Date(), "HH:mm")
                font.family: uiFont
                font.pixelSize: 74
                font.weight: Font.DemiBold
                color: textColor
            }

            Text {
                id: clockDate
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatDate(new Date(), "dddd, dd MMMM")
                font.family: uiFont
                font.pixelSize: 15
                color: mutedColor
            }
        }

        Timer {
            interval: 1000
            running: true
            repeat: true
            onTriggered: {
                var d = new Date()
                clockTime.text = Qt.formatTime(d, "HH:mm")
                clockDate.text = Qt.formatDate(d, "dddd, dd MMMM")
            }
        }

        Column {
            width: parent.width
            spacing: 10

            TextField {
                id: userInput
                width: parent.width
                height: 44
                text: userModel.lastUser
                placeholderText: "Username"
                font.family: uiFont
                font.pixelSize: 13
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 14
                rightPadding: 14
                background: Rectangle {
                    radius: 10
                    color: Qt.rgba(0.075, 0.08, 0.10, 0.92)
                    border.width: userInput.activeFocus ? 1 : 0
                    border.color: accentColor
                }
                Keys.onReturnPressed: passInput.forceActiveFocus()
            }

            TextField {
                id: passInput
                width: parent.width
                height: 44
                echoMode: TextInput.Password
                placeholderText: "Password"
                font.family: uiFont
                font.pixelSize: 13
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 14
                rightPadding: 14
                focus: true
                background: Rectangle {
                    radius: 10
                    color: Qt.rgba(0.075, 0.08, 0.10, 0.92)
                    border.width: passInput.activeFocus ? 1 : 0
                    border.color: accentColor
                }
                Keys.onReturnPressed: sddm.login(userInput.text, passInput.text, sessionBox.currentIndex)
            }

            Text {
                id: errorLabel
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                font.family: uiFont
                font.pixelSize: 12
                color: "#F87171"
                visible: text.length > 0
            }
        }
    }

    // Minimal Bottom Bar: Session Selector + Power Actions
    Row {
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottomMargin: 28
        spacing: 12

        ComboBox {
            id: sessionBox
            width: 170
            height: 34
            model: sessionModel
            textRole: "name"
            currentIndex: sessionModel.lastIndex
            font.family: uiFont
            font.pixelSize: 12
            background: Rectangle {
                radius: 8
                color: Qt.rgba(0.075, 0.08, 0.10, 0.85)
            }
            contentItem: Text {
                leftPadding: 12
                text: sessionBox.displayText
                font: sessionBox.font
                color: textColor
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
            }
        }

        Button {
            text: "Sleep"
            height: 34
            font.family: uiFont
            font.pixelSize: 12
            onClicked: sddm.suspend()
            background: Rectangle { radius: 8; color: Qt.rgba(0.075, 0.08, 0.10, 0.85) }
            contentItem: Text { text: parent.text; color: mutedColor; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter; leftPadding: 12; rightPadding: 12 }
        }

        Button {
            text: "Reboot"
            height: 34
            font.family: uiFont
            font.pixelSize: 12
            onClicked: sddm.reboot()
            background: Rectangle { radius: 8; color: Qt.rgba(0.075, 0.08, 0.10, 0.85) }
            contentItem: Text { text: parent.text; color: mutedColor; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter; leftPadding: 12; rightPadding: 12 }
        }

        Button {
            text: "Power Off"
            height: 34
            font.family: uiFont
            font.pixelSize: 12
            onClicked: sddm.powerOff()
            background: Rectangle { radius: 8; color: Qt.rgba(0.075, 0.08, 0.10, 0.85) }
            contentItem: Text { text: parent.text; color: "#F87171"; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter; leftPadding: 12; rightPadding: 12 }
        }
    }

    Connections {
        target: sddm
        function onLoginFailed() {
            errorLabel.text = "Authentication failed"
            passInput.text = ""
            passInput.forceActiveFocus()
        }
    }
}
