#pragma once

#include "frame_view.h"
#include "floor_scheme_view.h"
#include "mohr-frame/src/bridge.rs.h"

#include <QMainWindow>
#include <QPointer>
#include <QHash>
#include <memory>
#include <cstdint>
#include <limits>

class QTreeWidget;
class QDockWidget;
class QFormLayout;
class QTabWidget;
class QTableWidget;
class QTextEdit;
class QCheckBox;
class QComboBox;
class QSpinBox;
class QDoubleSpinBox;
class QLineEdit;
class QLabel;
class QThread;
class QPushButton;
class QAction;

class MainWindow final : public QMainWindow {
  Q_OBJECT
public:
  explicit MainWindow(QWidget *parent = nullptr);
  ~MainWindow() override;
  void openPath(const QString &path);
private:
  void setupUi();
  void refresh();
  void refreshScene();
  void refreshInspector();
  void refreshAxisDescription();
  void refreshResults();
  void refreshCalculationUi();
  void selectObject(bool rod, int index);
  void newProject();
  void openProject();
  bool saveProject(bool choosePath);
  void exportWord();
  rust::Vec<mohr::ForceReportDiagramDto> forceReportDiagrams() const;
  void importProject(bool xlsx);
  void geometryEditor();
  void propertyEditor();
  void stiffnessEditor(int mode);
  void motionEditor();
  void manualMotionEditor();
  void settingsEditor();
  void solveFem();
  void solveFloor();
  void solveForceMethod();
  bool collectForceMethodChoices(
    rust::Vec<mohr::ForceSupportReleaseDto> &supports,
    rust::Vec<mohr::ForceHingeCutDto> &hinges,
    rust::Vec<std::uint32_t> &memberCuts,
    rust::Vec<mohr::ForceSectionCutDto> &sectionCuts);
  void refreshForceMethodChoices();
  void refreshForceMethodViews();
  void rebuildForceMethodContributionTabs();
  void refreshForceMethodSumTable();
  void showError(const QString &message);
  QString pathForSave();
  QVector<QPointF> points() const;
  QStringList pointNames() const;
  QVector<QPair<int, int>> edges() const;
  QStringList edgeNames() const;
  void updateTitle();
  void restoreUiSettings();
  void saveUiSettings();

  rust::Box<mohr::Document> document_;
  QTabWidget *tabs_ = nullptr;
  // 0..4 — основные страницы, 5 — ручные эпюры, 6 — схема МКЭ,
  // 7 — местные оси, 8 — поэтажные эпюры, 9..13 — метод сил.
  FrameView *views_[14] = {};
  QTabWidget *manualSceneTabs_ = nullptr;
  QTabWidget *floorTabs_ = nullptr;
  FloorSchemeView *floorSchemeView_ = nullptr;
  QComboBox *floorSideChoice_ = nullptr;
  QComboBox *floorPinChoice_ = nullptr;
  QTabWidget *femSceneTabs_ = nullptr;
  QTabWidget *forceMethodTabs_ = nullptr;
  QTableWidget *forceSupportTable_ = nullptr;
  QTableWidget *forceHingeTable_ = nullptr;
  QTableWidget *forceMemberCutTable_ = nullptr;
  QTableWidget *forceSectionCutTable_ = nullptr;
  QCheckBox *forceEducational_ = nullptr;
  QCheckBox *forceSymmetry_ = nullptr;
  QCheckBox *forceAxial_ = nullptr;
  QComboBox *forceUnitChoice_ = nullptr;
  QComboBox *forceLoadDiagramChoice_ = nullptr;
  QComboBox *forceDiagramChoice_ = nullptr;
  QComboBox *forceFinalDiagramChoice_ = nullptr;
  QVector<FrameView*> forceContributionViews_;
  QVector<QWidget*> forceContributionPages_;
  QVector<QLabel*> forceContributionLabels_;
  QWidget *forceSumPage_ = nullptr;
  FrameView *forceSumView_ = nullptr;
  QComboBox *forceSumStepChoice_ = nullptr;
  QComboBox *forceSumRodChoice_ = nullptr;
  QDoubleSpinBox *forceSumPosition_ = nullptr;
  QComboBox *forceSumSideChoice_ = nullptr;
  QTableWidget *forceSumTable_ = nullptr;
  QTextEdit *forceEquations_ = nullptr;
  QTextEdit *forceProducts_ = nullptr;
  QTextEdit *forceChecks_ = nullptr;
  QLabel *forceDegree_ = nullptr;
  bool forceMethodSolved_ = false;
  quint64 forceChoiceRevision_ = std::numeric_limits<quint64>::max();
  QComboBox *femCaseChoice_ = nullptr;
  QWidget *axisPage_ = nullptr;
  QWidget *calcOptions_ = nullptr;
  QWidget *femResultControls_ = nullptr;
  QLabel *calcSummary_ = nullptr;
  QPushButton *calcOptionsButton_ = nullptr;
  QPushButton *exportButton_ = nullptr;
  QAction *exportWordAction_ = nullptr;
  QAction *floorAction_ = nullptr;
  QCheckBox *unitX_ = nullptr;
  QCheckBox *unitY_ = nullptr;
  QCheckBox *unitPhi_ = nullptr;
  QCheckBox *forceEffect_ = nullptr;
  QCheckBox *thermalEffect_ = nullptr;
  QCheckBox *kinematicEffect_ = nullptr;
  QComboBox *axisRodChoice_ = nullptr;
  QLabel *axisDescription_ = nullptr;
  QTreeWidget *tree_ = nullptr;
  QWidget *inspector_ = nullptr;
  QFormLayout *inspectorForm_ = nullptr;
  QTextEdit *resultText_ = nullptr;
  QDockWidget *projectDock_ = nullptr;
  QDockWidget *propertiesDock_ = nullptr;
  QDockWidget *resultsDock_ = nullptr;
  bool selectedRod_ = false;
  int selectedIndex_ = -1;
  bool reactionActual_ = true;
  bool showValues_ = true;
  int displayDecimals_ = 2;
  int themeIndex_ = 2;
  ViewColors colors_;
  bool customColors_ = false;
  bool femSolved_ = false;
  int femField_ = 0;
  int floorField_ = 0;
  bool floorFromRight_ = true;
  bool floorPinOnRight_ = true;
  int femCase_ = 0;
  int manualFields_[3] = {0, 3, 3};
  double lastPrepareMs_ = 0.0;
  double lastSceneMs_ = 0.0;
  QHash<int, double> diagramHeights_;
  QPointer<QThread> worker_;
};
