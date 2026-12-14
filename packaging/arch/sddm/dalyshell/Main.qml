import QtQuick
import QtQuick.Controls as Controls

Rectangle {
    id: root
    width: 1920
    height: 1080
    color: "#0A0B0F"

    // SDDM instantiates Main.qml once per screen and injects `primaryScreen` (bool).
    // Show the login form, clock, and power controls ONLY on the primary display;
    // secondary displays render only the calm dimmed wallpaper backdrop.
    readonly property bool isPrimaryScreen: (typeof primaryScreen !== "undefined") ? Boolean(primaryScreen) : true

    readonly property color accentColor: (config && config.accentColor) ? config.accentColor : "#A78BFA"
    readonly property color surfaceColor: (config && config.surfaceColor) ? config.surfaceColor : "#131419"
    readonly property color textColor: (config && config.textColor) ? config.textColor : "#F2F3F7"
    readonly property color mutedColor: (config && config.mutedColor) ? config.mutedColor : "#8E93A0"
    readonly property string uiFont: (config && config.fontFamily) ? config.fontFamily : "Inter"

    function doLogin() {
        errorLabel.text = ""
        var idx = sessionBox.currentIndex >= 0 ? sessionBox.currentIndex : 0
        sddm.login(userInput.text, passInput.text, idx)
    }

    // Full-bleed wallpaper across ALL monitors (primary + secondary)
    Image {
        id: bgImage
        anchors.fill: parent
        source: (config && config.background) ? config.background : ""
        fillMode: Image.PreserveAspectCrop
        visible: status === Image.Ready
    }

    // Calm matte scrim for clean readability on every screen
    Rectangle {
        anchors.fill: parent
        color: isPrimaryScreen ? "#740A0B0F" : "#820A0B0F"
        visible: bgImage.visible
    }

    // Primary-monitor-only UI (macOS Sequoia / DalyLock 1:1 composition)
    Item {
        id: primaryUi
        anchors.fill: parent
        visible: root.isPrimaryScreen
        enabled: root.isPrimaryScreen

        // Upper-third Date + Sleek Typographic Clock
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            y: Math.round(parent.height * 0.14)
            spacing: 6

            Text {
                id: clockDate
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatDate(new Date(), "dddd, dd MMMM")
                font.family: uiFont
                font.pixelSize: 16
                font.weight: Font.Medium
                color: Qt.rgba(0.95, 0.96, 0.98, 0.78)
            }

            Text {
                id: clockTime
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatTime(new Date(), "HH:mm")
                font.family: uiFont
                font.pixelSize: 88
                font.weight: Font.DemiBold
                font.letterSpacing: -2.0
                color: textColor
            }
        }

        Timer {
            interval: 1000
            running: root.isPrimaryScreen
            repeat: true
            onTriggered: {
                var d = new Date()
                clockTime.text = Qt.formatTime(d, "HH:mm")
                clockDate.text = Qt.formatDate(d, "dddd, dd MMMM")
            }
        }

        // Lower-third Clean Flat Frosted Login Capsule
        Column {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: bottomStrip.top
            anchors.bottomMargin: 44
            spacing: 10
            width: 272

            Controls.TextField {
                id: userInput
                width: parent.width
                height: 42
                text: userModel.lastUser
                placeholderText: "Username"
                font.family: uiFont
                font.pixelSize: 13
                font.weight: Font.Medium
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 16
                rightPadding: 16
                selectByMouse: true
                background: Rectangle {
                    radius: 21
                    color: Qt.rgba(0.08, 0.085, 0.11, 0.78)
                    border.width: 1
                    border.color: userInput.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.13)
                }
                Keys.onReturnPressed: passInput.forceActiveFocus()
                Keys.onEnterPressed: passInput.forceActiveFocus()
            }

            Controls.TextField {
                id: passInput
                width: parent.width
                height: 42
                echoMode: TextInput.Password
                placeholderText: "Enter password"
                font.family: uiFont
                font.pixelSize: 13
                color: textColor
                placeholderTextColor: mutedColor
                leftPadding: 16
                rightPadding: 44
                focus: root.isPrimaryScreen
                selectByMouse: true
                background: Rectangle {
                    radius: 21
                    color: Qt.rgba(0.08, 0.085, 0.11, 0.78)
                    border.width: 1
                    border.color: passInput.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.13)
                }
                Keys.onReturnPressed: root.doLogin()
                Keys.onEnterPressed: root.doLogin()

                Rectangle {
                    anchors.right: parent.right
                    anchors.rightMargin: 5
                    anchors.verticalCenter: parent.verticalCenter
                    width: 32
                    height: 32
                    radius: 16
                    color: submitMouse.containsMouse ? accentColor : Qt.rgba(1, 1, 1, 0.10)

                    Text {
                        anchors.centerIn: parent
                        text: "→"
                        font.family: uiFont
                        font.pixelSize: 14
                        font.weight: Font.DemiBold
                        color: submitMouse.containsMouse ? "#0D0E12" : textColor
                    }

                    MouseArea {
                        id: submitMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.doLogin()
                    }
                }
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

        // Minimal Bottom Bar: Session Selector + Power Actions
        Row {
            id: bottomStrip
            anchors.bottom: parent.bottom
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottomMargin: 28
            spacing: 8

            Controls.ComboBox {
                id: sessionBox
                width: 176
                height: 34
                model: sessionModel
                textRole: "name"
                currentIndex: sessionModel.lastIndex >= 0 ? sessionModel.lastIndex : 0
                font.family: uiFont
                font.pixelSize: 12

                background: Rectangle {
                    radius: 17
                    color: Qt.rgba(0.08, 0.085, 0.11, 0.76)
                    border.width: 1
                    border.color: sessionBox.activeFocus ? accentColor : Qt.rgba(1, 1, 1, 0.10)
                }

                contentItem: Text {
                    leftPadding: 14
                    rightPadding: 26
                    text: sessionBox.displayText
                    font: sessionBox.font
                    color: textColor
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                }

                indicator: Text {
                    anchors.right: parent.right
                    anchors.rightMargin: 12
                    anchors.verticalCenter: parent.verticalCenter
                    text: "▾"
                    font.pixelSize: 11
                    color: mutedColor
                }

                delegate: Controls.ItemDelegate {
                    id: sessionDelegate
                    width: sessionBox.width
                    height: 32
                    highlighted: sessionBox.highlightedIndex === index
                    contentItem: Text {
                        text: model.name
                        font.family: uiFont
                        font.pixelSize: 12
                        color: sessionDelegate.highlighted ? textColor : mutedColor
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        leftPadding: 10
                    }
                    background: Rectangle {
                        radius: 8
                        color: sessionDelegate.highlighted ? Qt.rgba(1, 1, 1, 0.09) : "transparent"
                    }
                }

                popup: Controls.Popup {
                    y: -implicitHeight - 6
                    width: sessionBox.width
                    padding: 4
                    contentItem: ListView {
                        clip: true
                        implicitHeight: contentHeight
                        model: sessionBox.popup.visible ? sessionBox.delegateModel : null
                        currentIndex: sessionBox.highlightedIndex
                    }
                    background: Rectangle {
                        radius: 12
                        color: surfaceColor
                        border.width: 1
                        border.color: Qt.rgba(1, 1, 1, 0.10)
                    }
                }
            }

            Repeater {
                model: [
                    { label: "Sleep", action: "suspend", danger: false },
                    { label: "Reboot", action: "reboot", danger: false },
                    { label: "Power Off", action: "powerOff", danger: true }
                ]

                delegate: Rectangle {
                    id: actionBtn
                    width: btnLabel.implicitWidth + 26
                    height: 34
                    radius: 17
                    color: btnMouse.containsMouse
                        ? Qt.rgba(1, 1, 1, 0.12)
                        : Qt.rgba(0.08, 0.085, 0.11, 0.76)
                    border.width: 1
                    border.color: Qt.rgba(1, 1, 1, 0.10)

                    Text {
                        id: btnLabel
                        anchors.centerIn: parent
                        text: modelData.label
                        font.family: uiFont
                        font.pixelSize: 12
                        font.weight: Font.Medium
                        color: modelData.danger ? "#F87171" : (btnMouse.containsMouse ? textColor : mutedColor)
                    }

                    MouseArea {
                        id: btnMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            if (modelData.action === "suspend") sddm.suspend()
                            else if (modelData.action === "reboot") sddm.reboot()
                            else if (modelData.action === "powerOff") sddm.powerOff()
                        }
                    }
                }
            }
        }
    }

    Connections {
        target: sddm
        function onLoginFailed() {
            if (!root.isPrimaryScreen) return
            errorLabel.text = "Authentication failed"
            passInput.text = ""
            passInput.forceActiveFocus()
        }
    }

    Component.onCompleted: {
        if (!root.isPrimaryScreen) return
        if (userInput.text.length === 0) {
            userInput.forceActiveFocus()
        } else {
            passInput.forceActiveFocus()
        }
    }
}
